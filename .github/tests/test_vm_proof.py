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
        base = {"CHANGES": "success", "NEEDED": "true", "MAIN": "false", "LIST": "success", "VM": "success",
                "RAN": '["a","b"]', "PROVEN_BY": "{}", "TOTAL": "2", "NIGHTLY": "false"}
        with tempfile.TemporaryDirectory() as d:
            out = os.path.join(d, "out")
            open(out, "w").close()
            r = subprocess.run(["bash", "-e", "-c", gate_script()], capture_output=True, text=True,
                               env={**os.environ, **base, **env, "GITHUB_OUTPUT": out, "RUNNER_TEMP": d})
        return r.returncode == 0

    def test_every_test_that_ran_passed(self):
        self.assertTrue(self.gate())
        self.assertTrue(self.gate(MAIN="true"))
        for vm in ("failure", "cancelled", "skipped"):
            self.assertFalse(self.gate(VM=vm), vm)
        self.assertFalse(self.gate(LIST="failure", VM="skipped"))

    def test_a_change_no_vm_test_reads_passes_the_queue_never_main(self):
        self.assertTrue(self.gate(NEEDED="false", LIST="skipped", VM="skipped"))
        self.assertFalse(self.gate(NEEDED="false", LIST="skipped", VM="skipped", MAIN="true"))

    def test_a_test_that_passed_as_this_very_derivation_is_not_run_again(self):
        some = {"RAN": '["a"]', "PROVEN_BY": '{"b": "https://x/runs/1"}'}
        self.assertTrue(self.gate(**some))
        self.assertFalse(self.gate(**some, VM="failure"))
        every = {"RAN": "[]", "PROVEN_BY": '{"a": "u", "b": "u"}', "VM": "skipped"}
        self.assertTrue(self.gate(**every))
        self.assertTrue(self.gate(**every, MAIN="true"))

    def test_every_test_runs_or_stands_on_a_proof(self):
        self.assertFalse(self.gate(RAN='["a"]'))
        self.assertFalse(self.gate(RAN="[]", VM="skipped"))

    def test_the_nightly_run_never_stands_on_a_proof(self):
        self.assertFalse(self.gate(MAIN="true", NIGHTLY="true", RAN='["a"]', PROVEN_BY='{"b": "u"}'))
        self.assertTrue(self.gate(MAIN="true", NIGHTLY="true"))

    def test_a_failed_changes_job_fails(self):
        self.assertFalse(self.gate(CHANGES="failure"))


class Plan(unittest.TestCase):
    """.github/vm-plan.py: a test stands on an earlier pass only of its very
    derivation, as evaluated here at that run's commit, in a run of main's
    code whose own matrix job passed; nothing a run wrote is read"""

    DRV = "/nix/store/" + "a" * 32 + "-vm-test-run-access.drv"
    OTHER = "/nix/store/" + "b" * 32 + "-vm-test-run-access.drv"

    def setUp(self):
        spec = importlib.util.spec_from_file_location("vm_plan", GITHUB / "vm-plan.py")
        self.m = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.m)
        self.evaluated = []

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

    def job(self, conclusion="success", attempt=1, run=7, sha="c" * 40, name="vm (access)"):
        return {"name": name, "conclusion": conclusion, "run_attempt": attempt, "run_id": run, "head_sha": sha}

    def plan(self, runs, jobs, g=None, there=None, container=False, mode="proofs"):
        if isinstance(runs, dict):
            runs = [runs]
        there = there if there is not None else {"access": {"drv": self.DRV, "container": container}}

        def get(path):
            if "/workflows/vm.yml/runs" in path:
                return {"workflow_runs": runs}
            if "/jobs" in path:
                rid = int(path.split("/runs/")[1].split("/")[0])
                return {"jobs": jobs.get(rid, []) if isinstance(jobs, dict) else jobs}
            # artifacts and check runs are never read: anything a workflow
            # wrote (the reviewer's forged vm-drvs check run) counts for nothing
            raise AssertionError(f"read {path}")

        def evaluate_(sha, checks):
            self.evaluated.append((sha, tuple(checks)))
            return there
        drvs = {"access": {"drv": self.DRV, "container": container}}
        return self.m.plan(drvs, mode, get, g or self.G(landed=True), evaluate_)

    def test_a_pass_in_a_run_of_main_s_code_counts(self):
        for g in (self.G(landed=True), self.G(same=True)):
            self.assertEqual(self.plan(self.run_(), [self.job()], g=g)["proven"], {"access": "https://x/runs/7"})
        main = self.run_(head_branch="main", event="push", triggering_actor={"login": "David-Bascom05"})
        self.assertEqual(self.plan(main, [self.job()], g=self.G(landed=True))["run"], [])
        # a branch called main decides nothing: only the commit does
        self.assertEqual(self.plan(main, [self.job()], g=self.G())["run"], ["access"])

    def test_a_queue_run_with_its_own_edited_workflow_counts_for_nothing(self):
        # neither landed nor main's .github: whatever it printed, uploaded or recorded
        self.assertEqual(self.plan(self.run_(), [self.job()], g=self.G())["run"], ["access"])
        self.assertEqual(self.evaluated, [])

    def test_the_drv_is_evaluated_here_never_taken_from_a_run(self):
        # a drv the run claims, recorded anywhere, is never read: only the
        # evaluation at its commit; a different drv there runs the test
        self.assertEqual(self.plan(self.run_(), [self.job()], there={"access": {"drv": self.OTHER, "container": False}})["run"], ["access"])
        self.assertEqual(self.evaluated, [("c" * 40, ("access",))])
        self.assertEqual(self.plan(self.run_(), [self.job()], there={})["run"], ["access"])

    def test_only_this_run_s_own_matrix_job_counts(self):
        self.assertEqual(self.plan(self.run_(path=".github/workflows/app.yml"), [self.job()])["run"], ["access"])
        for j in [self.job(run=8), self.job(sha="d" * 40), self.job(name="vm (alerts)"), self.job(name="access"),
                  self.job(conclusion="failure"), self.job(conclusion="cancelled")]:
            self.assertEqual(self.plan(self.run_(), [j])["run"], ["access"], j)
        for run in [self.run_(triggering_actor={"login": "David-Bascom05"}), self.run_(head_branch="feature"),
                    self.run_(event="push"), self.run_(head_repository={"id": 2})]:
            self.assertEqual(self.plan(run, [self.job()])["run"], ["access"], run)

    def test_the_latest_attempt_decides(self):
        self.assertEqual(self.plan(self.run_(), [self.job("failure", 1), self.job("success", 2)])["run"], [])
        self.assertEqual(self.plan(self.run_(), [self.job("success", 1), self.job("failure", 2)])["run"], ["access"])

    def test_a_container_test_always_runs(self):
        self.assertEqual(self.plan(self.run_(), [self.job()], container=True)["run"], ["access"])
        self.assertEqual(self.evaluated, [])

    def test_few_candidates_one_evaluation_a_commit(self):
        main_old = self.run_(id=5, head_branch="main", event="push", head_sha="e" * 40)
        main_new = self.run_(id=6, head_branch="main", event="push", head_sha="f" * 40)
        queue = self.run_(id=7)
        jobs = {5: [self.job(run=5, sha="e" * 40)], 6: [self.job(run=6, sha="f" * 40)], 7: [self.job()]}
        class G:
            def landed(self, sha):
                return sha in ("e" * 40, "f" * 40)

            def same_code(self, sha):
                return True
        # newest first: main_new is the landed candidate, evaluated alone
        out = self.plan([queue, main_new, main_old], jobs, g=G())
        self.assertEqual(list(out["proven"]), ["access"])
        self.assertEqual(self.evaluated, [("f" * 40, ("access",))])

    def test_the_nightly_run_and_a_dispatch_by_hand_run_everything(self):
        self.assertEqual(self.plan(self.run_(), [self.job()], mode="all")["run"], ["access"])

    def test_an_error_on_the_way_runs_the_test(self):
        def get(path):
            raise RuntimeError("gh: 401")
        drvs = {"access": {"drv": self.DRV, "container": False}}
        self.assertEqual(self.m.plan(drvs, "proofs", get, self.G(landed=True), lambda s, c: {})["run"], ["access"])

        def broken(sha, checks):
            raise SystemExit("evaluation failed")
        out = self.m.plan(drvs, "proofs", lambda p: {"workflow_runs": [self.run_()]} if "runs?" in p else {"jobs": [self.job()]},
                          self.G(landed=True), broken)
        self.assertEqual(out["run"], ["access"])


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
