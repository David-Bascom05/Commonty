#!/usr/bin/env python3
# What a queue run takes from an earlier one (.github/passed.py): every
# refusal, and that the workflows record and read it as it expects
import contextlib
import datetime
import importlib.util
import io
import os
import re
import subprocess
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.join(HERE, "..", "..")
spec = importlib.util.spec_from_file_location("passed", os.path.join(HERE, "..", "passed.py"))
passed = importlib.util.module_from_spec(spec)
spec.loader.exec_module(passed)

NOW = datetime.datetime(2030, 1, 10, tzinfo=datetime.timezone.utc)
KEY = "vm abcdefghijklmnopqrstuvwxyz012345-test.drv"
CI, MAIN_CI = "c" * 40, "d" * 40


def run(**over):
    r = {"id": 7, "run_attempt": 1, "path": ".github/workflows/vm.yml@refs/heads/queue/1",
         "repository": {"id": 1}, "head_repository": {"id": 1}, "head_branch": "queue/1",
         "event": "workflow_dispatch", "triggering_actor": {"login": "github-actions[bot]"},
         "head_commit": {"tree_id": "t"}}
    r.update(over)
    return r


def job(**over):
    j = {"run_id": 7, "name": "vm (git)", "conclusion": "success", "completed_at": "2030-01-09T00:00:00Z",
         "steps": [{"name": f"key {KEY}", "conclusion": "success"}]}
    j.update(over)
    return j


def read(r=None, jobs=None, ci=CI):
    def api(path):
        if "/workflows/" in path:
            return {"workflow_runs": [r or run()]}
        if "/git/trees/" in path:
            return {"tree": [{"path": ".github", "sha": ci}]}
        return {"jobs": jobs if jobs is not None else [job()]}
    with mock.patch.object(passed, "api", api), mock.patch.dict(os.environ, {"GITHUB_RUN_ID": "99"}):
        return passed.records("vm", [CI, MAIN_CI], NOW)


class Record(unittest.TestCase):
    def test_a_queue_runs_pass_counts(self):
        self.assertEqual(read(), [(7, "vm (git)", KEY, True, 1)])
        self.assertEqual(passed.vm(read()), {"vm (git)": [KEY]})
        self.assertEqual(len(read(ci=MAIN_CI)), 1)

    def test_runs_that_are_not_the_queues(self):
        for over in ({"path": ".github/workflows/other.yml@refs/heads/queue/1"},
                     {"head_repository": {"id": 2}}, {"repository": {}, "head_repository": {}},
                     {"head_branch": "main"}, {"head_branch": "x/queue/1"}, {"event": "push"},
                     {"event": "pull_request"}, {"triggering_actor": {"login": "someone"}},
                     {"triggering_actor": None}, {"id": 99}):
            self.assertEqual(read(run(**over)), [], over)

    def test_a_run_whose_ci_was_neither_this_nor_mains(self):
        self.assertEqual(read(ci="e" * 40), [])

    def test_jobs_and_steps_that_prove_nothing(self):
        step = {"name": f"key {KEY}", "conclusion": "success"}
        for over in ({"conclusion": "cancelled"}, {"conclusion": "skipped"}, {"conclusion": None},
                     {"completed_at": None}, {"completed_at": "2030-01-06T23:59:59Z"}, {"run_id": 8},
                     {"steps": [dict(step, conclusion="skipped")]}, {"steps": [dict(step, conclusion="failure")]},
                     {"steps": [dict(step, name=f"echo {KEY}")]}, {"steps": [dict(step, name="key short")]},
                     {"steps": []}):
            self.assertEqual(read(jobs=[job(**over)]), [], over)

    def test_a_failed_job_is_no_pass_and_spoils_the_key(self):
        failed = read(jobs=[job(conclusion="failure")])
        self.assertEqual(passed.vm(failed), {})
        self.assertEqual(passed.vm(read() + failed), {})
        self.assertFalse(passed.hit(read() + failed, KEY, ["vm (git)"]))

    def test_another_jobs_pass_is_not_this_ones(self):
        self.assertFalse(passed.hit(read(), KEY, ["linux"]))
        self.assertEqual(passed.vm([(7, "linux", KEY, True, 1)]), {})

    def test_a_flaky_test_is_never_taken(self):
        with mock.patch.object(passed, "FLAKY", ("vm (git)",)):
            self.assertEqual(passed.vm(read()), {})
            self.assertFalse(passed.hit(read(), KEY, ["vm (git)"]))

    def test_every_leg_and_every_job_in_one_run(self):
        k = "a" * 40
        one, two = (7, "walk (1)", k, True, 2), (7, "walk (2)", k, True, 2)
        self.assertTrue(passed.hit([one, two], k, ["walk"]))
        self.assertFalse(passed.hit([one], k, ["walk"]))
        self.assertFalse(passed.hit([one, (8, "walk (2)", k, True, 2)], k, ["walk"]))
        self.assertFalse(passed.hit([one, two], "b" * 40, ["walk"]))
        tests = [(7, "platforms (windows-latest)", k, True, 1)]
        lint = (7, "platforms-lint", k, True, 1)
        self.assertFalse(passed.hit(tests, k, ["platforms", "platforms-lint"]))
        self.assertFalse(passed.hit([lint], k, ["platforms", "platforms-lint"]))
        self.assertTrue(passed.hit(tests + [lint], k, ["platforms", "platforms-lint"]))

    def test_the_step_says_how_many_legs(self):
        k = "a" * 40
        got = read(jobs=[job(name="walk (1)", steps=[{"name": f"key {k} of 3", "conclusion": "success"}])])
        self.assertEqual(got, [(7, "walk (1)", k, True, 3)])


class Main(unittest.TestCase):
    def out(self, env, records):
        out = io.StringIO()
        with mock.patch.dict(os.environ, env, clear=True), mock.patch.object(passed, "records", records), \
             mock.patch.object(passed, "git", lambda *a: "c d"), mock.patch("sys.argv", ["passed.py", "vm"]), \
             contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
            passed.main()
        return out.getvalue()

    def test_only_a_queue_run_reads_and_an_error_tests_everything(self):
        queue = {"GITHUB_REF": "refs/heads/queue/2", "GITHUB_EVENT_NAME": "workflow_dispatch"}
        one = lambda *a: [(7, "vm (git)", KEY, True, 1)]
        self.assertIn(KEY, self.out(queue, one))
        for env in ({}, dict(queue, GITHUB_REF="refs/heads/main"), dict(queue, GITHUB_REF="refs/tags/app-v1"),
                    dict(queue, GITHUB_EVENT_NAME="push")):
            self.assertEqual(self.out(env, one), "passed={}\n", env)

        def broken(*a):
            raise RuntimeError("503")
        self.assertEqual(self.out(queue, broken), "passed={}\n")


class Keys(unittest.TestCase):
    def test_a_key_follows_every_file_and_what_was_asked(self):
        def key(files, asked=("u",), leave=passed.VM_SCRIPTS):
            listed = "".join(f"100644 blob {sha}\t{name}\n" for name, sha in files.items())
            with mock.patch.object(passed, "git", lambda *a: listed):
                return passed.key("linux", list(asked), leave)
        base = {"app/a.rs": "1", "Cargo.lock": "2", ".github/workflows/app.yml": "3", "tests/x/y.py": "4"}
        for name in ("app/a.rs", "Cargo.lock", ".github/workflows/app.yml"):
            self.assertNotEqual(key(base), key(dict(base, **{name: "9"})), name)
        self.assertNotEqual(key(base), key(base, ("v",)))
        self.assertEqual(key(base), key(dict(base, **{"tests/x/y.py": "9"})))
        self.assertNotEqual(key(base, leave=None), key(dict(base, **{"tests/x/y.py": "9"}), leave=None))

    def test_no_job_that_leaves_the_vm_scripts_out_reads_one(self):
        # what app.yml's and storage.yml's tests run: the crates, the app and
        # the two workflows' own shell lines
        found = subprocess.run(["git", "grep", "-nE", r"tests/[A-Za-z0-9_/-]+\.py", "--", "app", "core", "workers",
                                ".github/workflows/app.yml", ".github/workflows/storage.yml", ".github/app-build.sh",
                                ":!*.md", ":!*.nix"], cwd=ROOT, capture_output=True, text=True).stdout
        code = [line for line in found.splitlines()
                if not re.match(r"[^:]+:\d+:\s*(//|#)", line)]
        self.assertEqual(code, [])

    def test_the_base_is_part_of_the_key(self):
        with mock.patch.object(passed, "git", lambda *a: "100644 blob 1\ta.rs\n"):
            self.assertNotEqual(passed.asked("app", "a" * 40)["linux"][0], passed.asked("app", "b" * 40)["linux"][0])

    def jobs_of(self, workflow):
        with open(os.path.join(ROOT, ".github/workflows", workflow + ".yml")) as f:
            parts = re.split(r"(?m)^  ([a-z0-9-]+):\n", f.read().split("\njobs:\n", 1)[1])
        return dict(zip(parts[1::2], parts[2::2]))

    def test_the_token_meets_none_of_the_changes_code(self):
        for workflow in ("app", "storage", "os", "vm"):
            job = self.jobs_of(workflow)["passed"]
            job = "\n".join(line for line in job.splitlines() if not line.startswith("  #"))
            self.assertNotIn("uses:", job)
            self.assertNotRegex(job, r": write\b|\n    if:|needs:")
            # main's copy reads, isolated, from a directory holding nothing
            self.assertIn("git show origin/main:.github/passed.py > ../passed.py", job)
            self.assertEqual(re.findall(r"python3.*", job), [f'python3 -I ../passed.py {workflow} >> "$GITHUB_OUTPUT"'])

    def test_every_tested_job_records_its_key(self):
        for workflow, jobs in (("app", ("linux", "walk", "platforms", "platforms-lint", "android")),
                               ("storage", ("tests",)), ("os", ("boxes", "cargo-nix", "rust-checks", "ci-windows"))):
            found = self.jobs_of(workflow)
            for name in jobs:
                self.assertRegex(found[name], r"- name: key \$\{\{ needs\.changes\.outputs\.\w+_key \}\} "
                                 r"of \$\{\{ strategy\.job-total \}\}", name)

    def test_vm_records_what_the_action_says_it_tests(self):
        self.assertIn("- name: key ${{ steps.vm.outputs.key }}", self.jobs_of("vm")["vm"])


if __name__ == "__main__":
    unittest.main()
