"""What the workflows must keep (docs/design/ci.md): GitHub's own runners, no
pull request near a secret or a cache, a failure fails.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""

import importlib.util
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import unittest

GITHUB = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(GITHUB))
import changes  # noqa: E402
import units  # noqa: E402


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, GITHUB / path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


queue, gate = load("merge_queue", "queue.py"), load("release_gate", "release/gate.py")  # queue is Python's own too

WORKFLOWS = GITHUB / "workflows"


def jobs(text):
    """Each job's id and its lines, from a workflow's `jobs:` block."""
    block = text.split("\njobs:\n", 1)[1]
    out = {}
    for part in re.split(r"\n(?=  [a-z][a-z0-9_-]*:\n)", "\n" + block):
        head = re.match(r"\s*([a-z][a-z0-9_-]*):\n", part)
        if head:
            out[head.group(1)] = part
    return out


class Workflows(unittest.TestCase):
    def test_no_workflow_runs_on_a_machine_of_our_own(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            # what a workflow does, not what its comments say
            text = "\n".join(l for l in path.read_text().splitlines() if not l.lstrip().startswith("#"))
            self.assertNotIn("pull_request_target", text, path.name)
            self.assertNotIn("self-hosted", text, path.name)
            self.assertNotIn("kvm\"]", text, path.name)

    # pushing to a pull request starts no test: only the label's workflow
    # listens, checks nothing out and starts the queue
    def test_no_test_workflow_runs_on_a_pull_request(self):
        listening = []
        for path in sorted(WORKFLOWS.glob("*.yml")):
            text = "\n".join(l for l in path.read_text().splitlines() if not l.lstrip().startswith("#"))
            on = text.split("\non:\n", 1)[1].split("\n\n", 1)[0]
            if re.search(r"^  pull_request", on, re.M):
                listening.append(path.name)
        self.assertEqual(listening, ["queue-label.yml"])
        label = (WORKFLOWS / "queue-label.yml").read_text()
        self.assertIn("types: [labeled]", label)
        self.assertNotIn("actions/checkout", label)

    def test_the_gated_workflows_name_their_base_and_gate_on_every_job(self):
        for name in ("app", "os", "proofs", "deps", "storage", "vm"):
            text = (WORKFLOWS / f"{name}.yml").read_text()
            titles = "inputs.base && format('{0} queue/base {1}', github.workflow, inputs.base) || github.workflow }}"
            if name == "vm":
                titles = "inputs.check && format('{0} by hand {1}', github.workflow, inputs.check) || " + titles
            if name == "app":
                titles = "inputs.macs && 'app the Mac on main' || inputs.only && format('app by hand only {0}', inputs.only) || " + titles
            self.assertIn("run-name: ${{ " + titles, text, name)
            js = jobs(text)
            if name == "deps":
                self.assertEqual(sorted(js), ["cargo-deny"])
                continue
            gate = js[f"{name}-required"]
            named = set(re.findall(r"[\w-]+", re.search(r"needs: \[(.*)\]", gate).group(1)))
            self.assertEqual(named, set(js) - {f"{name}-required", "caches", "cache", "mac"}, name)
            self.assertIn("grep -qE 'failure|cancelled'", gate, name)
            # runs after a red job, and waits for no machine once the run is cancelled
            self.assertRegex(gate, r"\n    if: \$\{\{ !cancelled\(\)", name)
            self.assertNotRegex(text, r"\n    if: .*always\(\)", name)

    def test_the_tests_that_need_nix_have_it_in_ci(self):
        checks = jobs((WORKFLOWS / "os.yml").read_text())["checks"]
        self.assertRegex(checks, r"VM_PLAN_NEEDS_NIX: \$\{\{ steps\.steps\.outputs\.flake == 'true' && '1' \|\| '' \}\}\n +run: \|(\n.*)*?\.github/\$d")

    def test_no_run_takes_what_another_run_built(self):
        """but main's caches, for the tests alone (test_only_main_s_cache_builds_save_a_cache)"""
        crates = GITHUB / "actions/nix-crates/action.yml"
        for path in [*sorted(WORKFLOWS.glob("*.yml")), *sorted(GITHUB.glob("actions/*/action.yml"))]:
            text = path.read_text()
            if path == crates:
                # one folder, out of the cache kept.yml saves on main, and no other
                line = 'echo "extra-substituters = file://$RUNNER_TEMP/crates?trusted=true"'
                self.assertEqual(text.count(line), 1)
                text = text.replace(line, "")
                self.assertEqual(re.findall(r"\n +(?:restore-)?keys?: (.*)", text), ["nix-crates-"] * 2)
            self.assertNotRegex(text, r"ghcr\.io|--import\b|nix copy --from|substituters", path.name)
        users = {(p.name, n) for p in WORKFLOWS.glob("*.yml") for n, j in jobs(p.read_text()).items() if "actions/nix-crates" in j}
        self.assertEqual(users, {("os.yml", "checks")})
        # nor does the step that runs a test have the job's token
        vm = jobs((WORKFLOWS / "vm.yml").read_text())["vm"]
        self.assertNotRegex(vm, r"GH_TOKEN|github\.token|: write|cache/save")
        self.assertEqual(re.findall(r"\n +(?:restore-)?keys?: (.*)", vm), ["nix-kept-"] * 2)
        self.assertIn("sudo sed -i '/^access-tokens/d' /etc/nix/nix.conf", vm.split("vm-plan.py run")[0])

    def test_one_file_names_the_rust_of_every_job(self):
        self.assertRegex((GITHUB.parent / "rust-toolchain.toml").read_text(), r'(?m)^channel = "\d+\.\d+\.\d+"$')
        for path in [*sorted(WORKFLOWS.glob("*.yml")), *sorted(GITHUB.glob("actions/*/action.yml"))]:
            text = path.read_text()
            if path.name == "release.yml":  # no action of its own (test_release.py): the same file, read there
                text = text.replace("uses: dtolnay/rust-toolchain@39008827e6b4319a349e9a42dfc90579dd25f1ca # stable\n        with:\n"
                                    "          toolchain: ${{ steps.rust.outputs.channel }}\n", "uses: ./.github/actions/rust\n")
            if path.parent.name != "rust":
                self.assertNotRegex(text, r"rust-toolchain@|rustup (default|update|toolchain install (?!\"\$NIGHTLY\"))|toolchain: ", path.name)
            for name, job in jobs(text).items() if path.parent == WORKFLOWS else ():
                if re.search(r"\bcargo (build|test|check|clippy|run|install|tauri|miri)\b|app-build\.sh|test-run\.py", re.sub(r"(?m)^ *#.*", "", job)):
                    self.assertIn("uses: ./.github/actions/rust\n", job, f"{path.name}, {name}")

    def test_the_version_is_read_where_the_job_stands(self):
        for path in (GITHUB / "actions/rust/action.yml", WORKFLOWS / "release.yml"):
            text = path.read_text()
            step = re.search(r"(?m)^( +)channel=\$\(sed .*\n(?:\1.*\n)+", text)
            with tempfile.TemporaryDirectory() as d:
                out = pathlib.Path(d, "out")
                subprocess.run(["bash", "-euc", step[0]], cwd=d, check=True,
                               env={"PATH": os.environ["PATH"], "GITHUB_WORKSPACE": str(GITHUB.parent), "GITHUB_OUTPUT": str(out)})
                self.assertRegex(out.read_text(), r"^channel=\d+\.\d+\.\d+\n$", path.name)

    def test_no_job_may_fail_unseen(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            if path.name != "release.yml":
                self.assertNotIn("continue-on-error", path.read_text(), path.name)
        self.assertNotIn("continue-on-error", (GITHUB / "actions/vm-test/action.yml").read_text())

    def test_a_change_s_own_code_meets_no_token_that_writes(self):
        writers = {(p.name, name) for p in WORKFLOWS.glob("*.yml") if p.name != "release.yml"
                   for name, job in jobs(p.read_text()).items() if re.search(r": write\b", job)}
        # each on main alone, or checking nothing out
        self.assertEqual(writers, {("again.yml", "again"), ("app.yml", "caches"), ("app.yml", "mac"), ("queue-label.yml", "start"), ("queue.yml", "queue"),
                                   ("restore-test.yml", "alert"), ("android-lost.yml", "alert")})
        self.assertNotIn("checkout", (WORKFLOWS / "again.yml").read_text())
        for name in ("restore-test.yml", "android-lost.yml"):
            self.assertNotIn("checkout", jobs((WORKFLOWS / name).read_text())["alert"])
        self.assertNotIn("checkout", jobs((WORKFLOWS / "app.yml").read_text())["mac"])
        self.assertNotIn("GH_TOKEN", (GITHUB / "actions/vm-test/action.yml").read_text())

    # nothing signs or stores what passed: no queue run reads anything a run
    # wrote (the releases' own workflow apart)
    def test_no_test_workflow_signs_anything(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            if path.name == "release.yml":
                continue
            for name, job in jobs(path.read_text()).items():
                self.assertNotIn("id-token: write", job, (path.name, name))
                self.assertNotIn("attestations: ", job, (path.name, name))

    # needs.<job> of a job not named in needs is empty, silently
    def test_every_job_names_the_jobs_it_reads(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            for name, job in jobs(path.read_text()).items():
                line = re.search(r"(?m)^    needs: *(.+)$", job)
                named = set(re.findall(r"[\w-]+", line.group(1))) if line else set()
                self.assertEqual(set(re.findall(r"needs\.([\w-]+)\.", job)) - named, set(), (path.name, name))

    def test_only_main_s_cache_builds_save_a_cache(self):
        action = (GITHUB / "actions/cargo-cache/action.yml").read_text()
        for match in re.finditer(r"\n( *)- if: (.*)\n\1  uses: actions/cache/save@", action):
            self.assertIn("inputs.keep == 'true' && github.ref == 'refs/heads/main'", match.group(2))
        for path in sorted(WORKFLOWS.glob("*.yml")):
            text = path.read_text()
            for match in re.finditer(r"\n( *)- (?:if: (.*)\n\1  )?uses: actions/cache/save@", text):
                on_main = "github.ref == 'refs/heads/main'" if path.name in ("kept.yml", "passed.yml") else "needs.changes.outputs.mode == 'cache'"
                # the iPhone branches' own, which GitHub gives no other branch (test_the_iphone_s_run_is_its_branches_alone)
                on_main = "startsWith(github.ref, 'refs/heads/claude/iphone-')" if path.name == "iphone.yml" else on_main
                self.assertIn(on_main, match.group(2) or "", path.name)
            for match in re.finditer(r"          save: true\n          keep: (.*)\n", text):
                # inputs.macs is main's alone (test_main_s_mac_runs_by_itself_after_a_merge)
                self.assertIn(match.group(1), ("false", "${{ needs.changes.outputs.mode == 'cache' }}",
                                               "${{ needs.changes.outputs.mode == 'cache' || inputs.macs == true }}"), path.name)
            self.assertEqual(text.count("          save: true\n"), text.count("          keep: "), path.name)
            self.assertNotRegex(text, r"uses: actions/cache@", f"{path.name}: restore and save apart")

    def test_the_iphone_s_run_is_its_branches_alone(self):
        text = (WORKFLOWS / "iphone.yml").read_text()
        on = triggers(text)
        self.assertEqual(re.findall(r"(?m)^  ([\w-]+):", on), ["push", "workflow_dispatch"])
        self.assertIn('    branches: ["claude/iphone-*"]\n', on)
        # its cache: no key of another workflow's, read or written, and one for each Cargo.lock
        self.assertEqual(text.count("          key: ${{ steps.key.outputs.key }}\n"), 2)
        self.assertIn('run: echo "key=iphone-', text)
        self.assertEqual(re.findall(r"restore-keys: (.*)", text), ["iphone-"])
        self.assertEqual(text.count("actions/cache/save@"), 1)
        # one Mac at a time, and no part of what a merge waits for
        self.assertEqual(len(re.findall(r"runs-on: macos", text)), 1)
        self.assertIn("    concurrency:\n      group: iphone-mac\n", jobs(text)["simulator"])
        self.assertNotIn("iphone", (GITHUB / "queue.py").read_text())
        # no Apple account: nothing signs, and no secret is named
        self.assertNotRegex(text, r"secrets\.|TEAM|APPLE_|notarytool")

    def test_what_ships_reads_no_cache_and_a_tag_starts_nothing(self):
        for name in ("release.yml", "package.yml"):
            for marker in ("actions/cache", "cargo-cache", "rust-cache", "cache-nix", "cargo-unify", "nix-crates"):
                self.assertNotIn(marker, (WORKFLOWS / name).read_text(), name)
        for path in WORKFLOWS.glob("*.yml"):
            self.assertNotRegex(triggers(path.read_text()), r"\n    tags:", path.name)

    def test_a_package_is_started_by_hand_alone_for_each_system_the_gate_starts(self):
        text = (WORKFLOWS / "package.yml").read_text()
        self.assertEqual(re.findall(r"(?m)^  ([\w-]+):", triggers(text)), ["workflow_dispatch"])
        gate = (GITHUB / "release/gate.py").read_text()
        platforms = re.search(r"options: \[(.*)\]", text).group(1).split(", ")
        self.assertIn("PLATFORMS = [" + ", ".join(f'"{p}"' for p in platforms) + "]", gate)
        self.assertIn("run-name: package ${{ inputs.platform }}\n", text)


def triggers(text):
    """The workflow's `on:` block"""
    block = text.split("\non:\n", 1)[1]
    return block[:re.search(r"\n[a-z]", block).start()]


class App(unittest.TestCase):
    def setUp(self):
        self.jobs = jobs((WORKFLOWS / "app.yml").read_text())

    def test_the_tested_builds_unify_features(self):
        for job in ("linux", "walk-build", "walk", "platforms", "platforms-lint", "android"):
            body = self.jobs[job]
            # before the cache, whose key names the cargo that built it
            self.assertLess(body.index("actions/cargo-unify"), body.index("actions/cargo-cache"), job)

    def test_a_step_s_condition_names_only_what_its_job_sets(self):
        # an unset one is empty, and the step is left out without a word
        for name, body in self.jobs.items():
            for var in set(re.findall(r"(?m)^ +if:.*\benv\.(\w+)", body)) - {"CARGO_CACHE_FRESH"}:
                self.assertRegex(body, rf"(?m)^      {var}: ", name)

    def test_the_walk_s_machines_share_one_build_and_one_alone_builds_for_itself(self):
        build, walk = self.jobs["walk-build"], self.jobs["walk"]
        many = re.search(r"if: contains\(needs\.changes\.outputs\.walk, '(.+)'\)", build).group(1)
        self.assertIn(many, json.dumps(units.shards(units.SECTIONS)))
        self.assertNotIn(many, json.dumps(units.shards(["mail"])))
        self.assertNotIn(many, json.dumps(units.shards([])))
        # what compiles is left out when the build is handed over, and only then
        steps = walk.split("\n      - ")[1:]
        for own in ("actions/rust\n", "actions/cargo-unify", "actions/cargo-cache", "app-build.sh"):
            found = [s for s in steps if own in s]
            self.assertTrue(found, own)
            for s in found:
                self.assertIn("if: needs.walk-build.result == 'skipped'", s, own)
        # a build that failed or was stopped walks nothing, and fails the gate
        self.assertIn("""contains(fromJSON('["success", "skipped"]'), needs.walk-build.result)""", walk)
        self.assertIn("walk-build", re.search(r"needs: \[(.*)\]", self.jobs["app-required"]).group(1))
        # every program the native check and the walk's git world look for
        handed = build.split("-C target/debug", 1)[1].split("\n      - ", 1)[0].split()
        check = (GITHUB.parent / "app/check-native-ui.sh").read_text()
        for name in re.search(r"for helper in (.+); do", check).group(1).split() + ["commonty-app", "commonty-test-agent"]:
            self.assertIn(name, handed)

    def test_main_s_cache_builds_run_no_test(self):
        for job in ("linux", "platforms"):
            tests = [s for s in self.jobs[job].split("\n      - ") if re.search(r"test-run\.py|cargo test (?!--no-run)", s)]
            self.assertTrue(tests, job)
            for step in tests:
                self.assertIn("if: env.MODE == 'test'", step, job)


    def test_a_cache_holds_what_its_job_s_clippy_reads(self):
        # clippy reads nothing the build wrote: left out of main's cache run,
        # it checks every outside crate again in each run
        for job in ("linux", "platforms"):
            step = next(s for s in self.jobs[job].split("\n      - ") if "cargo clippy" in s)
            self.assertNotIn("mode", re.search(r"if: (.*)", step).group(1), job)
            self.assertIn("env.CARGO_CACHE_FRESH != 'true'", step, job)

    def test_main_s_mac_runs_by_itself_after_a_merge(self):
        text = (WORKFLOWS / "app.yml").read_text()
        # one run at a time that ends, and of those that wait the newest
        self.assertIn("  group: ${{ github.workflow }}-${{ inputs.macs && 'mac' || github.event_name == 'push' && github.ref ||", text)
        self.assertIn("  cancel-in-progress: ${{ github.event_name != 'push' && !inputs.macs }}\n", text)
        # started by the runs for main alone, never by itself: its mode is test
        mac = self.jobs["mac"]
        self.assertIn("if: needs.changes.outputs.mode == 'cache' && github.event_name != 'schedule'\n", mac)
        self.assertIn('gh workflow run app.yml -R "$GITHUB_REPOSITORY" --ref main -f macs=true\n', mac)
        # its build is kept for the next
        self.assertIn("keep: ${{ needs.changes.outputs.mode == 'cache' || inputs.macs == true }}", self.jobs["platforms"])
        self.assertIn("(needs.changes.outputs.mode == 'cache' || inputs.macs && github.ref == 'refs/heads/main')", self.jobs["caches"])
        script = re.search(r"run: \|\n((?: {10}.*\n)+)", self.jobs["changes"].split("id: plan")[1]).group(1)
        script = script.replace("python3 -B .github/changes.py app", 'echo "$ONLY"')
        self.assertIn("echo", script)
        for macs, one, ref, code, said in (("true", "", "main", 0, "mac"), ("false", "", "main", 0, ""), ("", "windows", "queue/1", 0, "windows"),
                                           ("true", "", "queue/1", 1, None), ("true", "windows", "main", 1, None)):
            got = subprocess.run(["bash", "-e", "-c", script], capture_output=True, text=True,
                                 env={**os.environ, "MACS": macs, "ONLY": one, "GITHUB_REF": f"refs/heads/{ref}"})
            self.assertEqual(got.returncode, code, got)
            if said is not None:
                self.assertEqual(got.stdout.strip(), said)

    def test_main_s_mac_is_proof_for_its_own_job_alone(self):
        title = re.search(r"run-name: \$\{\{ inputs\.macs && '([^']+)' \|\|", (WORKFLOWS / "app.yml").read_text()).group(1)
        self.assertEqual(title, changes.MAC)
        sha, base = "c" * 40, "b" * 40
        run = {"id": 1, "run_number": 1, "path": ".github/workflows/app.yml", "head_sha": sha, "status": "completed", "conclusion": "success",
               "event": "workflow_dispatch", "head_branch": "main", "display_title": title, "triggering_actor": {"login": "github-actions[bot]"},
               "repository": {"id": 1}, "head_repository": {"id": 1, "full_name": gate.REPO}}
        # no landing and no release goes by it
        self.assertFalse(queue.Queue.genuine(None, run | {"head_branch": "queue/7"}, "app.yml", sha, 7, base))
        self.assertFalse(gate.complete(run, "app", sha))
        self.assertTrue(changes.Run(run, "app").counts)
        self.assertFalse(changes.Run(run, "os").counts)

    def test_a_run_of_one_system_is_proof_for_nobody(self):
        """app.yml's `only`: every reader of an app run goes by its title"""
        text = (WORKFLOWS / "app.yml").read_text()
        names = re.search(r"\n      only:\n(?:        .*\n)*?        options: \[\"\", (.*)\]\n        default: \"\"\n", text).group(1).split(", ")
        self.assertEqual(set(names), set(changes.ONLY))
        self.assertNotIn("mac", names)
        # and it never stops the queue's own run of that branch
        self.assertIn("|| !inputs.only && startsWith(github.ref, 'refs/heads/queue/') && github.ref ||", text)
        sha, base = "c" * 40, "b" * 40
        bot = {"login": "github-actions[bot]"}
        green = {"id": 1, "run_number": 1, "path": ".github/workflows/app.yml", "head_sha": sha, "status": "completed", "conclusion": "success",
                 "event": "workflow_dispatch", "triggering_actor": bot, "repository": {"id": 1}, "head_repository": {"id": 1, "full_name": gate.REPO}}
        landing = lambda r: queue.Queue.genuine(None, r, "app.yml", sha, 7, base)  # noqa: E731
        release = lambda r: gate.complete(r, "app", sha)  # noqa: E731
        later = lambda r: changes.Run(r, "app").counts  # noqa: E731
        on_queue, on_main = green | {"head_branch": "queue/7"}, green | {"head_branch": "main"}
        # as they are named today, each counts where it should
        self.assertTrue(landing(on_queue | {"display_title": f"app queue/base {base}"}))
        self.assertTrue(release(on_main | {"display_title": "app"}))
        for name in names:
            title = {"display_title": f"app by hand only {name}"}
            for r in (on_queue | title, on_main | title):
                self.assertFalse(landing(r) or release(r) or later(r), title)


class Skipped(unittest.TestCase):
    """GitHub skips a job whose condition names no status function when any job
    before it was skipped, however far back."""

    def jobs(self, text):
        body = text[text.index("\njobs:\n") + 7:]
        parts = re.split(r"(?m)^  ([\w-]+):\n", body)[1:]
        out = {}
        for name, job in zip(parts[::2], parts[1::2]):
            needs = re.search(r"(?m)^    needs: *(.+)$", job)
            cond = re.search(r"(?m)^    if: *((?:.|\n)*?)(?=\n    [\w-]+:|\n      -|\Z)", job)
            out[name] = (re.findall(r"[\w-]+", needs.group(1)) if needs else [], cond.group(1) if cond else None)
        return out

    def silent(self, jobs):
        def before(name, seen):
            for n in jobs[name][0]:
                if n not in seen:
                    seen.add(n)
                    before(n, seen)
            return seen
        for name, (needs, cond) in jobs.items():
            if needs and not re.search(r"(always|cancelled|failure|success)\(\)", cond or ""):
                yield from ((name, far) for far in sorted(before(name, set()) - set(needs)) if jobs[far][1])

    def test_no_job_is_skipped_for_one_further_back_than_it_names(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            self.assertEqual(list(self.silent(self.jobs(path.read_text()))), [], path.name)

    def test_the_rule_sees_the_case_it_is_for(self):
        text = """
jobs:
  window:
    if: false
    steps: []
  platforms:
    needs: [window]
    if: ${{ !cancelled() }}
    steps: []
  clean:
    needs: [platforms]
    steps: []
"""
        self.assertEqual(list(self.silent(self.jobs(text))), [("clean", "window")])


class Folders(unittest.TestCase):
    """A job that works in a folder of its own names the repository's scripts by $GITHUB_WORKSPACE."""

    RELATIVE = re.compile(r"""(?:^|[\s;(])(?:python3?|bash|sh|"\$PY")(?: -\S+)* \.github/""", re.M)

    def lost(self, text):
        out = []
        for name, job in jobs(text).items():
            head, *steps = re.split(r"\n      - ", job)
            if not re.search(r"defaults:\n\s+run:\n(?:\s+shell:.*\n)?\s+working-directory: ", head):
                continue
            for step in steps:
                code = "\n".join(l for l in step.splitlines() if not l.lstrip().startswith("#"))
                if "working-directory: ${{ github.workspace }}" not in code and self.RELATIVE.search(code):
                    out.append(name)
        return out

    def test_no_script_is_looked_for_in_the_jobs_own_folder(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            self.assertEqual(self.lost(path.read_text()), [], path.name)

    def test_the_rule_sees_the_case_it_is_for(self):
        text = (WORKFLOWS / "app.yml").read_text()
        whole = 'python3 -B "$GITHUB_WORKSPACE/.github/test-run.py"'
        self.assertIn(whole, text)
        self.assertEqual(self.lost(text.replace(whole, "python3 -B .github/test-run.py")), ["linux", "platforms"])


if __name__ == "__main__":
    unittest.main()
