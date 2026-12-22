"""vm.yml's gate on a proven tree, and the order its tests start in.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""

import importlib.util
import json
import os
import pathlib
import subprocess
import tempfile
import unittest

GITHUB = pathlib.Path(__file__).resolve().parent.parent


def gate_script():
    text = (GITHUB / "workflows" / "vm.yml").read_text()
    job = text[text.index("  vm-required:"):]
    run = job[job.index("        run: |\n") + len("        run: |\n"):]
    lines = []
    for line in run.splitlines():
        if not line.startswith("          ") and line.strip():
            break
        lines.append(line[10:])
    return "\n".join(lines)


class Gate(unittest.TestCase):
    def gate(self, **env):
        base = {"CHANGES": "success", "NEEDED": "true", "PROVEN": "false", "BASE_PROVEN": "false",
                "TREE": "t" * 40, "MAIN": "false", "LIST": "success", "VM": "success",
                "RAN": '["a","b"]', "PROVEN_BY": "{}", "TOTAL": "2", "NIGHTLY": "false"}
        with tempfile.TemporaryDirectory() as d:
            out = os.path.join(d, "out")
            open(out, "w").close()
            r = subprocess.run(["bash", "-e", "-c", gate_script()], capture_output=True, text=True,
                               env={**os.environ, **base, **env, "GITHUB_OUTPUT": out, "RUNNER_TEMP": d})
            proved = "prove=true" in open(out).read()
        return r.returncode == 0, proved

    def test_main_on_a_proven_tree_passes_without_running_and_proves_nothing_new(self):
        self.assertEqual(self.gate(MAIN="true", PROVEN="true", VM="skipped"), (True, False))

    def test_a_merge_the_queue_did_not_test_runs_everything_on_main(self):
        self.assertEqual(self.gate(MAIN="true", PROVEN="false", VM="skipped")[0], False)
        self.assertEqual(self.gate(MAIN="true", PROVEN="false", VM="success"), (True, True))
        self.assertEqual(self.gate(MAIN="true", PROVEN="false", VM="failure")[0], False)

    def test_only_main_may_pass_on_a_proof(self):
        self.assertEqual(self.gate(MAIN="false", PROVEN="true", VM="skipped")[0], False)

    def test_the_queue_proves_what_it_ran(self):
        self.assertEqual(self.gate(), (True, True))
        self.assertEqual(self.gate(VM="failure")[0], False)
        self.assertEqual(self.gate(VM="cancelled")[0], False)
        self.assertEqual(self.gate(LIST="failure", VM="skipped")[0], False)

    def test_a_change_no_vm_test_reads_proves_its_tree_only_on_a_proven_base(self):
        self.assertEqual(self.gate(NEEDED="false", LIST="skipped", VM="skipped"), (True, False))
        self.assertEqual(self.gate(NEEDED="false", LIST="skipped", VM="skipped", BASE_PROVEN="true"), (True, True))

    def test_a_test_that_passed_as_this_very_derivation_is_not_run_again(self):
        some = {"RAN": '["a"]', "PROVEN_BY": '{"b": "https://x/runs/1"}'}
        self.assertEqual(self.gate(**some), (True, True))
        self.assertEqual(self.gate(**some, VM="failure")[0], False)
        every = {"RAN": "[]", "PROVEN_BY": '{"a": "u", "b": "u"}', "VM": "skipped"}
        self.assertEqual(self.gate(**every), (True, True))
        self.assertEqual(self.gate(**every, MAIN="true"), (True, True))

    def test_every_test_runs_or_stands_on_a_proof(self):
        self.assertEqual(self.gate(RAN='["a"]')[0], False)
        self.assertEqual(self.gate(RAN="[]", VM="skipped")[0], False)

    def test_the_nightly_run_never_stands_on_a_proof(self):
        self.assertEqual(self.gate(MAIN="true", NIGHTLY="true", RAN='["a"]', PROVEN_BY='{"b": "u"}')[0], False)
        self.assertEqual(self.gate(MAIN="true", NIGHTLY="true"), (True, True))

    def test_a_failed_changes_job_fails(self):
        self.assertEqual(self.gate(CHANGES="failure")[0], False)


class Plan(unittest.TestCase):
    """.github/vm-plan.py: a test stands on an earlier pass only of its very
    derivation, in a run made by main's code, as that run's own list job
    recorded it and its own matrix job passed"""

    DRV = "/nix/store/" + "a" * 32 + "-vm-test-run-access.drv"
    OTHER = "/nix/store/" + "b" * 32 + "-vm-test-run-access.drv"
    RUNNER = {"image": "ubuntu24 20261215.1", "kernel": "6.11.0-1018-azure", "zfs": "2.2.2"}

    def setUp(self):
        spec = importlib.util.spec_from_file_location("vm_plan", GITHUB / "vm-plan.py")
        self.m = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.m)

    class G:
        def __init__(self, landed=False, same=False):
            self.l, self.s = landed, same

        def landed(self, sha):
            return self.l

        def same_code(self, sha):
            return self.s

    def run_(self, **over):
        r = {"id": 7, "path": ".github/workflows/vm.yml", "head_branch": "queue/12", "event": "workflow_dispatch",
             "triggering_actor": {"login": "github-actions[bot]"}, "repository": {"id": 1},
             "head_repository": {"id": 1}, "html_url": "https://x/runs/7", "head_sha": "c" * 40}
        r.update(over)
        return r

    def record(self, drv=None, container=False, run=7, app="github-actions", external="7", runner=None):
        summary = json.dumps({"run": run, "drvs": {"access": {"drv": drv or self.DRV, "container": container}},
                              "runner": runner or self.RUNNER})
        return {"name": "vm-drvs", "app": {"slug": app}, "external_id": external, "output": {"summary": summary}}

    def job(self, conclusion="success", attempt=1, run=7, sha="c" * 40, name="vm (access)"):
        return {"name": name, "conclusion": conclusion, "run_attempt": attempt, "run_id": run, "head_sha": sha}

    def plan(self, run, jobs, checks=None, g=None, container=False, mode="proofs"):
        checks = [self.record(container=container)] if checks is None else checks

        def get(path):
            if "/workflows/vm.yml/runs" in path:
                return {"workflow_runs": [run]}
            if "/check-runs" in path:
                return {"check_runs": checks}
            if "/jobs" in path:
                return {"jobs": jobs}
            raise AssertionError(path)
        drvs = {"access": {"drv": self.DRV, "container": container}}
        return self.m.plan(drvs, mode, get, g or self.G(landed=True), self.RUNNER)

    def test_a_pass_in_a_run_of_main_s_code_counts(self):
        for g in (self.G(landed=True), self.G(same=True)):
            self.assertEqual(self.plan(self.run_(), [self.job()], g=g)["proven"], {"access": "https://x/runs/7"})
        main = self.run_(head_branch="main", event="push", triggering_actor={"login": "David-Bascom05"})
        self.assertEqual(self.plan(main, [self.job()], g=self.G())["run"], [])

    def test_a_queue_run_with_its_own_edited_workflow_counts_for_nothing(self):
        # neither landed nor main's .github: whatever it printed or recorded
        self.assertEqual(self.plan(self.run_(), [self.job()], g=self.G())["run"], ["access"])

    def test_a_record_of_a_drv_never_built_here_counts_for_nothing(self):
        self.assertEqual(self.plan(self.run_(), [self.job()], checks=[self.record(drv=self.OTHER)])["run"], ["access"])
        for forged in [self.record(app="someone"), self.record(external="8"), self.record(run=8)]:
            self.assertEqual(self.plan(self.run_(), [self.job()], checks=[forged])["run"], ["access"], forged)
        self.assertEqual(self.plan(self.run_(), [self.job()], checks=[])["run"], ["access"])

    def test_only_this_run_s_own_matrix_job_counts(self):
        self.assertEqual(self.plan(self.run_(path=".github/workflows/app.yml"), [self.job()])["run"], ["access"])
        for j in [self.job(run=8), self.job(sha="d" * 40), self.job(name="vm (alerts)"), self.job(name="access"),
                  self.job(conclusion="failure"), self.job(conclusion="cancelled")]:
            self.assertEqual(self.plan(self.run_(), [j])["run"], ["access"], j)
        for run in [self.run_(triggering_actor={"login": "David-Bascom05"}), self.run_(head_branch="feature"),
                    self.run_(event="push"), self.run_(head_repository={"id": 2})]:
            self.assertEqual(self.plan(run, [self.job()])["run"], ["access"], run)

    def test_the_latest_attempt_decides(self):
        failed_then_passed = [self.job("failure", 1), self.job("success", 2)]
        self.assertEqual(self.plan(self.run_(), failed_then_passed)["run"], [])
        passed_then_failed = [self.job("success", 1), self.job("failure", 2)]
        self.assertEqual(self.plan(self.run_(), passed_then_failed)["run"], ["access"])

    def test_a_container_test_needs_the_same_runner(self):
        self.assertEqual(self.plan(self.run_(), [self.job()], container=True)["run"], [])
        other = dict(self.RUNNER, image="ubuntu24 20270101.1")
        self.assertEqual(self.plan(self.run_(), [self.job()], checks=[self.record(container=True, runner=other)],
                                   container=True)["run"], ["access"])

    def test_the_nightly_run_and_a_dispatch_by_hand_run_everything(self):
        self.assertEqual(self.plan(self.run_(), [self.job()], mode="all")["run"], ["access"])

    def test_an_unreadable_proof_runs_the_test(self):
        def get(path):
            raise RuntimeError("gh: 401")
        drvs = {"access": {"drv": self.DRV, "container": False}}
        self.assertEqual(self.m.plan(drvs, "proofs", get, self.G(landed=True), self.RUNNER)["run"], ["access"])


class Code(unittest.TestCase):
    """which commits hold main's code: landed ones, and ones whose .github is
    main's byte for byte"""

    def test_landed_and_same_code(self):
        spec = importlib.util.spec_from_file_location("vm_plan", GITHUB / "vm-plan.py")
        m = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(m)
        with tempfile.TemporaryDirectory() as d:
            env = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1",
                   "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@invalid",
                   "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@invalid"}
            g = lambda *a: subprocess.run(["git", "-C", d, *a], env=env, check=True, capture_output=True,  # noqa: E731
                                          text=True).stdout.strip()
            g("init", "-q", "-b", "main")
            os.makedirs(os.path.join(d, ".github"))

            def commit(path, text):
                with open(os.path.join(d, path), "w") as f:
                    f.write(text)
                g("add", "-A")
                g("commit", "-qm", path)
                return g("rev-parse", "HEAD")
            old = commit(".github/vm-plan.py", "main's plan")
            commit("README", "main moved on")
            g("checkout", "-q", "-b", "pr", old)
            tests_only = commit("tests.txt", "a test changed")
            g("checkout", "-q", "-b", "pr2", old)
            edited = commit(".github/vm-plan.py", "a pull request's own plan")
            g("checkout", "-q", "main")
            cwd = os.getcwd()
            os.chdir(d)
            try:
                git = m.Git(main="main")
                self.assertTrue(git.landed(old))
                self.assertFalse(git.landed(tests_only))
                self.assertTrue(git.same_code(tests_only))
                self.assertFalse(git.landed(edited))
                self.assertFalse(git.same_code(edited))
            finally:
                os.chdir(cwd)


class Order(unittest.TestCase):
    def setUp(self):
        spec = importlib.util.spec_from_file_location("vm_order", GITHUB / "vm-order.py")
        self.m = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.m)

    def test_unknown_first_then_longest_and_nothing_lost(self):
        checks = ["a", "b", "c", "d", "new"]
        out = self.m.order(checks, {"a": 60, "b": 3000, "c": 600, "d": 600})
        self.assertEqual(out, ["new", "b", "c", "d", "a"])
        self.assertEqual(sorted(out), sorted(checks))

    def test_no_times_keeps_the_order(self):
        self.assertEqual(self.m.order(["x", "a", "m"], {}), ["x", "a", "m"])


if __name__ == "__main__":
    unittest.main()
