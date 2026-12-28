"""What the workflows must keep (docs/design/ci.md): GitHub's own runners, no
pull request near a secret or a cache, a failure fails.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""

import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import textwrap
import unittest

GITHUB = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(GITHUB))
import units  # noqa: E402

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
                titles = "inputs.macs && 'app by hand the Macs caches' || " + titles
            self.assertIn("run-name: ${{ " + titles, text, name)
            js = jobs(text)
            if name == "deps":
                self.assertEqual(sorted(js), ["cargo-deny"])
                continue
            gate = js[f"{name}-required"]
            named = set(re.findall(r"[\w-]+", re.search(r"needs: \[(.*)\]", gate).group(1)))
            self.assertEqual(named, set(js) - {f"{name}-required", "caches", "cache"}, name)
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

    def test_no_job_may_fail_unseen(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            if path.name != "release.yml":
                self.assertNotIn("continue-on-error", path.read_text(), path.name)
        self.assertNotIn("continue-on-error", (GITHUB / "actions/vm-test/action.yml").read_text())

    def test_a_change_s_own_code_meets_no_token_that_writes(self):
        writers = {(p.name, name) for p in WORKFLOWS.glob("*.yml") if p.name != "release.yml"
                   for name, job in jobs(p.read_text()).items() if re.search(r": write\b", job)}
        # each on main alone, or checking nothing out
        self.assertEqual(writers, {("again.yml", "again"), ("app.yml", "caches"), ("queue-label.yml", "start"), ("queue.yml", "queue")})
        self.assertNotIn("checkout", (WORKFLOWS / "again.yml").read_text())
        self.assertNotIn("GH_TOKEN", (GITHUB / "actions/vm-test/action.yml").read_text())

    def test_only_a_job_that_never_had_a_machine_starts_again(self):
        text = (WORKFLOWS / "again.yml").read_text()
        # three times at most; no fork's run, no pull request's, and not the queue's own
        for held in ("run_attempt < 4", "head_repository.id == github.event.workflow_run.repository.id", "event == 'workflow_dispatch'"):
            self.assertIn(held, text)
        self.assertIn('branches-ignore: ["queue/**"]', triggers(text))
        script = textwrap.dedent(re.search(r"run: \|\n((?: {10}.*\n?)+)", text)[1])
        lost, by_hand = [{"message": "The job was not acquired by Runner of type hosted even after multiple attempts"}], [{"message": "The run was canceled by @someone."}]

        def job(id, conclusion, steps, name="platforms (macos-latest)"):
            return {"id": id, "name": name, "conclusion": conclusion, "steps": [{}] * steps}
        mac, gate, passed = job(1, "cancelled", 0), job(9, "failure", 3, "app-required"), job(8, "success", 5, "linux")
        for why, run, said, again in (
                ("the Mac alone", [passed, mac, gate], {1: lost}, True),
                ("two of them", [mac, job(2, "cancelled", 0), gate], {1: lost, 2: lost}, True),
                ("a test failed beside it", [mac, job(2, "failure", 7, "walk (3)"), gate], {1: lost, 2: []}, False),
                ("one stopped halfway beside it", [mac, job(2, "cancelled", 7), gate], {1: lost, 2: lost}, False),
                ("cancelled by hand", [mac, gate], {1: by_hand}, False),
                ("GitHub does not say why", [mac, gate], {1: []}, False),
                ("the gate alone", [passed, gate], {}, False)):
            with tempfile.TemporaryDirectory() as d:
                files = {"jobs": {"jobs": run}, **{f"said-{i}": m for i, m in said.items()}}
                for name, value in files.items():
                    pathlib.Path(d, name).write_text(json.dumps(value))
                gh = pathlib.Path(d, "gh")
                gh.write_text(f"""#!/usr/bin/env bash
cd {d}
case "$2 $3 $4" in
  "repos/o/r/actions/runs/7/jobs?per_page=100 --jq "*) jq -r "$4" jobs ;;
  "repos/o/r/check-runs/"*) n=${{2%/annotations}}; jq -r "$4" "said-${{n##*/}}" ;;
  "-X POST repos/o/r/actions/runs/7/rerun-failed-jobs") echo asked >> asked ;;
  *) echo "unknown: $*" >&2; exit 1 ;;
esac
""")
                gh.chmod(0o755)
                ended = subprocess.run(["bash", "-c", script], capture_output=True, text=True,
                                       env={**os.environ, "PATH": f"{d}:{os.environ['PATH']}", "RUN": "7", "GITHUB_REPOSITORY": "o/r"})
                self.assertEqual((ended.returncode, ended.stderr), (0, ""), why)
                self.assertEqual(pathlib.Path(d, "asked").exists(), again, (why, ended.stdout))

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
                self.assertIn(on_main, match.group(2) or "", path.name)
            for match in re.finditer(r"          save: true\n          keep: (.*)\n", text):
                self.assertIn(match.group(1), ("false", "${{ needs.changes.outputs.mode == 'cache' }}"), path.name)
            self.assertEqual(text.count("          save: true\n"), text.count("          keep: "), path.name)
            self.assertNotRegex(text, r"uses: actions/cache@", f"{path.name}: restore and save apart")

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
        for own in ("dtolnay/rust-toolchain", "actions/cargo-unify", "actions/cargo-cache", "app-build.sh"):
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

    def test_the_macs_caches_by_hand_are_the_daily_run_s_and_pass_nothing(self):
        text = (WORKFLOWS / "app.yml").read_text()
        name = re.search(r"run-name: \$\{\{ inputs\.macs && '([^']+)' \|\|", text).group(1)
        self.assertIsNone(re.fullmatch(r"app( queue/base [0-9a-f]{40})?", name))
        plan = re.search(r"run: \|\n((?: {10}.*\n)+)", self.jobs["changes"].split("id: plan")[1]).group(1)
        script = plan.replace("python3 -B .github/changes.py app", 'echo "$GITHUB_EVENT_NAME"')
        self.assertIn("echo", script)
        only = "linux=\nandroid=false\n"
        for macs, ref, code, said, out in (("true", "main", 0, "schedule", only), ("false", "main", 0, "workflow_dispatch", ""),
                                           ("", "main", 0, "workflow_dispatch", ""), ("true", "queue/1", 1, None, ""),
                                           ("false", "queue/1", 0, "workflow_dispatch", "")):
            with tempfile.NamedTemporaryFile("r") as outputs:
                got = subprocess.run(["bash", "-e", "-c", script], capture_output=True, text=True,
                                     env={**os.environ, "MACS": macs, "GITHUB_REF": f"refs/heads/{ref}",
                                          "GITHUB_EVENT_NAME": "workflow_dispatch", "GITHUB_OUTPUT": outputs.name})
                self.assertEqual((got.returncode, outputs.read()), (code, out), got)
                if said:
                    self.assertEqual(got.stdout.strip(), said)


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
        self.assertEqual(self.lost(text.replace(whole, "python3 -B .github/test-run.py")), ["linux"])


if __name__ == "__main__":
    unittest.main()
