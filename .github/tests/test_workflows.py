"""What the workflows must keep (docs/design/ci.md): GitHub's own runners, no
pull request near a secret or a cache, a failure fails.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""

import os
import pathlib
import re
import subprocess
import tempfile
import unittest

GITHUB = pathlib.Path(__file__).resolve().parent.parent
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
        self.assertIn("sudo sed -i '/^access-tokens/d' /etc/nix/nix.conf", vm.split("- name: The test")[0])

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

    def test_each_linux_package_carries_the_listener_with_its_licences(self):
        import json
        linux = json.loads((GITHUB.parent / "app/tauri/tauri.listen.json").read_text())["bundle"]["linux"]
        self.assertEqual(sorted(linux), ["appimage", "deb", "rpm"])
        for kind, one in linux.items():
            self.assertIn("/usr/lib/commonty/libcommonty_listen.so", one["files"], kind)
            self.assertEqual(len([f for f in one["files"] if f.startswith("/usr/share/doc/commonty/onnxruntime-")]), 2, kind)
        for name in ("release.yml", "package.yml"):
            text = (WORKFLOWS / name).read_text()
            self.assertIn("tauri/tauri.listen.json", text, name)
            self.assertLess(text.index("bash tauri/listen.sh take"), text.index("cargo tauri build"), name)
            # an hour's build only where the published file is not this source's
            self.assertRegex(text, r"if: steps\.listener\.outputs\.made == 'no'\n +run: bash tauri/listen\.sh build", name)

    def test_the_listener_is_taken_by_its_hash_or_built_and_never_another_file(self):
        import hashlib, io, json, shutil, subprocess, tarfile, tempfile
        root = GITHUB.parent
        with tempfile.TemporaryDirectory() as tmp:
            there = pathlib.Path(tmp)
            (there / "app/tauri").mkdir(parents=True)
            shutil.copy(root / "app/tauri/listen.sh", there / "app/tauri")
            shutil.copytree(root / "core/listen", there / "core/listen")
            made = there / "it.tar.gz"
            with tarfile.open(made, "w:gz") as t:
                one = tarfile.TarInfo("lib/libcommonty_listen.so")
                one.size = 3
                t.addfile(one, io.BytesIO(b"lib"))
            pin = json.loads((root / "app/tauri/listen.json").read_text())
            pin["url"], right = made.as_uri(), hashlib.sha256(made.read_bytes()).hexdigest()

            def take(sha):
                (there / "app/tauri/listen.json").write_text(json.dumps({**pin, "sha256": sha}))
                return subprocess.run(["bash", "app/tauri/listen.sh", "take"], cwd=there, capture_output=True, text=True)

            # the key in the commit is this source's: a change to core/listen says to publish again
            r = take(right)
            self.assertEqual((r.returncode, r.stdout), (0, "made=yes\n"), r.stderr)
            self.assertEqual((there / "app/tauri/listen/lib/libcommonty_listen.so").read_bytes(), b"lib")
            shutil.rmtree(there / "app/tauri/listen")
            r = take("0" * 64)
            self.assertNotEqual(r.returncode, 0)
            self.assertFalse((there / "app/tauri/listen").exists())
            with open(there / "core/listen/native/listen.cpp", "a") as f:
                f.write("\n")
            self.assertEqual(take(right).stdout, "made=no\n")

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
        for job in ("linux", "walk", "platforms", "platforms-lint", "android"):
            body = self.jobs[job]
            # before the cache, whose key names the cargo that built it
            self.assertLess(body.index("actions/cargo-unify"), body.index("actions/cargo-cache"), job)

    def test_a_step_s_condition_names_only_what_its_job_sets(self):
        # an unset one is empty, and the step is left out without a word
        for name, body in self.jobs.items():
            for var in set(re.findall(r"(?m)^ +if:.*\benv\.(\w+)", body)) - {"CARGO_CACHE_FRESH"}:
                self.assertRegex(body, rf"(?m)^      {var}: ", name)

    def test_main_s_cache_builds_run_no_test(self):
        for job in ("linux", "platforms"):
            tests = [s for s in self.jobs[job].split("\n      - ") if re.search(r"test-run\.py|cargo test (?!--no-run)", s)]
            self.assertTrue(tests, job)
            for step in tests:
                self.assertIn("if: env.MODE == 'test'", step, job)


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
