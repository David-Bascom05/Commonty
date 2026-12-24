#!/usr/bin/env python3
"""The release train's rules: python3 -m unittest discover -s .github/release -p 'test_*.py'"""
import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gate  # noqa: E402
import workers  # noqa: E402

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
REV = "c" * 40
# the merge's two parents, main before and the pull request's head, and the
# queue's commit of the same tree built from them
BASE, HEAD, QUEUE = "a" * 40, "b" * 40, "e" * 40
TREE = "f" * 40


def load_os():
    import importlib.util

    spec = importlib.util.spec_from_file_location("boxes", os.path.join(os.path.dirname(os.path.abspath(__file__)), "boxes.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def run(path, number, status="completed", conclusion="success", **over):
    r = {"path": path, "head_sha": QUEUE, "event": "workflow_dispatch", "head_branch": "queue/7",
         "triggering_actor": {"login": "github-actions[bot]"},
         "display_title": f"{path.rsplit('/', 1)[-1][:-4]} queue/base {BASE}",
         "head_repository": {"full_name": gate.REPO}, "repository": {"full_name": gate.REPO},
         "id": number, "check_suite_id": number * 10, "run_number": number, "run_attempt": 1,
         "status": status, "conclusion": conclusion}
    r.update(over)
    return r


FULL_NAMES = ["app-required", "os-required", "proofs-required", "cargo-deny", "storage-required", "vm-required"]


def check_run(name, suite, status="completed", conclusion="success", id=None):
    return {"name": name, "head_sha": QUEUE, "check_suite": {"id": suite}, "status": status, "conclusion": conclusion,
            "id": id if id is not None else suite * 100 + 1}


def job(name, conclusion="success", machine=True, id=None):
    return {"name": name, "conclusion": conclusion, "id": id, "runner_name": "GitHub Actions 1" if machine else "",
            "steps": [{"started_at": "2026-12-22T00:00:00Z"}] if machine else []}


def facts():
    names = FULL_NAMES
    return {
        "branch": {"protected": True, "protection": {"required_status_checks": {
            "contexts": names, "checks": [{"context": n, "app_id": 15368} for n in names]}}},
        "tags": [{"ref": "refs/tags/main-old"}],
        "compared": {"status": "ahead"},
        "merge": {"sha": REV, "tree": TREE, "parents": [BASE, HEAD]},
        "candidates": [{
            "queue": {"sha": QUEUE, "tree": TREE, "parents": [BASE, HEAD],
                      "message": f"queue: #7 a change\n\nQueue-PR: 7\nQueue-Head: {HEAD}\nQueue-At: t\nQueue-Base: {BASE}\n"},
            "runs": [run(p, i + 1) for i, p in enumerate(gate.FLOOR)],
            "check_runs": [check_run(n, (i + 1) * 10) for i, n in enumerate(names)] + [check_run("tests", 50, id=50_002),
                                                                                     check_run("vm (boot)", 60, id=60_002)],
            # each run's one attempt, as GitHub's job data has it
            "jobs": {(i + 1, 1): [job(n, id=(i + 1) * 1000 + 1)] for i, n in enumerate(names)},
        }],
        "full": None,
        # main before it: a commit with a full run, where the chain ends
        "before": fully_tested(BASE, "9" * 40),
    }


def full_runs(sha, first=101):
    """Every floor workflow dispatched by hand on main at sha, no base: passed"""
    runs = [run(p, first + i, head_sha=sha, head_branch="main", triggering_actor={"login": "David-Bascom05"},
                display_title=p.rsplit("/", 1)[-1][:-4]) for i, p in enumerate(gate.FLOOR)]
    checks = [dict(check_run(n, (first + i) * 10), head_sha=sha) for i, n in enumerate(FULL_NAMES)]
    checks.append(dict(check_run("tests", (first + 4) * 10, id=(first + 4) * 1000 + 2), head_sha=sha))
    checks.append(dict(check_run("vm (boot)", (first + 5) * 10, id=(first + 5) * 1000 + 2), head_sha=sha))
    jobs = {(first + i, 1): [job(n, id=(first + i) * 1000 + 1)] for i, n in enumerate(FULL_NAMES)}
    return {"runs": runs, "check_runs": checks, "jobs": jobs}


def fully_tested(sha, parent):
    return {"merge": {"sha": sha, "tree": "8" * 40, "parents": [parent]}, "candidates": [], "full": full_runs(sha)}


def attempts(f, *said):
    """app.yml's run (id 1) with an attempt for each of said, the last the
    newest: 'green', 'no machine', 'failed' (a test that ran), 'cut short'
    (a job with a machine, cancelled) or 'red' (the newest failed)"""
    f["candidates"][0]["runs"][0]["run_attempt"] = len(said)
    f["candidates"][0]["check_runs"] = [c for c in f["candidates"][0]["check_runs"] if c["name"] != "app-required"]
    for a, how in enumerate(said, 1):
        gate_id = 10_000 + a
        ok = how == "green"
        jobs = {"green": [job("linux")],
                "no machine": [job("platforms (macos-latest)", "cancelled", machine=False)],
                "failed": [job("linux", "failure")],
                "cut short": [job("platforms (macos-latest)", "cancelled")],
                "red": [job("linux", "failure")]}[how]
        f["candidates"][0]["jobs"][(1, a)] = jobs + [job("app-required", "success" if ok else "failure", id=gate_id)]
        f["candidates"][0]["check_runs"].append(check_run("app-required", 10, "completed", "success" if ok else "failure", id=gate_id))
    if said[-1] != "green":
        f["candidates"][0]["runs"][0]["conclusion"] = "failure"
    return f



class Gate(unittest.TestCase):
    def test_attempts_given_no_machine_then_green_pass(self):
        self.assertIsNone(gate.judge(attempts(facts(), "no machine", "no machine", "green"), REV))

    def test_a_real_failure_then_green_refuses(self):
        why = gate.judge(attempts(facts(), "failed", "green"), REV)
        self.assertIn("attempt 1 failed, and not for want of a machine", why)

    def test_a_job_with_a_machine_cancelled_then_green_refuses(self):
        self.assertIn("attempt 1 failed", gate.judge(attempts(facts(), "cut short", "green"), REV))
        self.assertIn("attempt 2 failed", gate.judge(attempts(facts(), "no machine", "cut short", "green"), REV))

    def test_no_runs_at_all_refuses(self):
        # main runs no CI (docs/design/ci.md): until the gate reads the
        # queue's runs, a commit has no push runs, and nothing is released
        f = facts()
        f["candidates"][0]["runs"], f["candidates"][0]["check_runs"], f["candidates"][0]["jobs"] = [], [], {}
        why = gate.judge(f, REV)
        for path in gate.FLOOR:
            self.assertIn(f"{path.rsplit('/', 1)[-1]}: no run", why)

    def test_a_missing_attempt_refuses(self):
        f = attempts(facts(), "no machine", "green")
        del f["candidates"][0]["jobs"][(1, 1)]
        self.assertIn("attempt 1's jobs not read", gate.judge(f, REV))

    def test_green_then_red_refuses(self):
        self.assertIsNotNone(gate.judge(attempts(facts(), "green", "red"), REV))

    def test_an_old_attempts_check_counts_unless_its_jobs_had_no_machine(self):
        # a failed app-required whose id belongs to no attempt GitHub gave no machine
        f = attempts(facts(), "no machine", "green")
        f["candidates"][0]["check_runs"].append(check_run("app-required", 10, "completed", "failure", id=999_999))
        self.assertIsNotNone(gate.judge(f, REV))

    def test_an_attempt_with_no_jobs_or_one_unfinished_refuses(self):
        f = attempts(facts(), "no machine", "green")
        f["candidates"][0]["jobs"][(1, 1)] = []
        self.assertIn("attempt 1's jobs not read", gate.judge(f, REV))
        f = attempts(facts(), "no machine", "green")
        f["candidates"][0]["jobs"][(1, 1)][0]["conclusion"] = None
        self.assertIn("attempt 1's jobs not read", gate.judge(f, REV))
        f = facts()
        f["candidates"][0]["jobs"][(1, 1)] = [job("linux")]
        self.assertIn("attempt 1's jobs not read", gate.judge(f, REV))

    def test_a_5xx_is_asked_again_and_any_other_answer_decides(self):
        import io
        import urllib.error
        from unittest import mock
        answers = [urllib.error.HTTPError("u", 502, "bad gateway", {}, None),
                   urllib.error.URLError("reset"), io.BytesIO(b'{"ok": true}')]

        def urlopen(request, timeout):
            a = answers.pop(0)
            if isinstance(a, Exception):
                raise a
            return a
        with mock.patch.object(gate.urllib.request, "urlopen", urlopen), mock.patch.object(gate.time, "sleep"):
            self.assertEqual(gate.GitHub("t").get("repos/x"), {"ok": True})
        answers = [urllib.error.HTTPError("u", 404, "not found", {}, None)]
        with mock.patch.object(gate.urllib.request, "urlopen", urlopen), mock.patch.object(gate.time, "sleep"):
            with self.assertRaises(gate.Refused):
                gate.GitHub("t").get("repos/x")
        answers = [urllib.error.HTTPError("u", 502, "bad gateway", {}, None) for _ in range(4)]
        with mock.patch.object(gate.urllib.request, "urlopen", urlopen), mock.patch.object(gate.time, "sleep"):
            with self.assertRaises(gate.Refused):
                gate.GitHub("t").get("repos/x")

    def test_gate_py_runs_alone_as_the_nightly_install_runs_it(self):
        # app/nightly/install.sh takes gate.py alone out of origin/main and runs it
        import shutil
        import socket
        import subprocess
        import time as clock
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        with tempfile.TemporaryDirectory() as d:
            shutil.copy(os.path.join(REPO, ".github/release/gate.py"), d)
            fake = subprocess.Popen([sys.executable, os.path.join(REPO, "tests/updates/github.py")],
                                    env={**os.environ, "PORT": str(port)}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            try:
                for _ in range(50):
                    try:
                        socket.create_connection(("127.0.0.1", port), timeout=1).close()
                        break
                    except OSError:
                        clock.sleep(0.1)
                env = {k: v for k, v in os.environ.items() if k not in ("GH_TOKEN", "GITHUB_TOKEN")}
                env.update(COMMONTY_GITHUB_API=f"http://127.0.0.1:{port}", GH_TOKEN="never-sent", PYTHONPATH="")
                results = {}
                for outcome in ("success", "failure", "admin"):
                    with open("/tmp/github-checks", "w") as fh:
                        fh.write(outcome)
                    results[outcome] = subprocess.run([sys.executable, "-I", os.path.join(d, "gate.py"), "check", REV],
                                                      cwd=d, env=env, capture_output=True, text=True)
            finally:
                fake.kill()
                fake.wait()
                with open("/tmp/github-checks", "w") as fh:
                    fh.write("success")
        self.assertEqual(results["success"].returncode, 0, results["success"].stdout + results["success"].stderr)
        self.assertNotEqual(results["failure"].returncode, 0)
        self.assertIn("proofs.yml", results["failure"].stdout + results["failure"].stderr)
        self.assertNotEqual(results["admin"].returncode, 0)
        self.assertIn("not a merge the queue made", results["admin"].stdout + results["admin"].stderr)

    def test_the_rule_is_the_queues(self):
        import json
        classify = gate.classify
        with open(os.path.join(REPO, "core/cli/src/releases/no_machine_cases.json")) as fh:
            cases = json.load(fh)
        for c in cases:
            self.assertEqual(classify(c["jobs"], c["gate"])[0], c["want"], c["case"])

    # a job left out for an earlier run's pass counts only where that run is
    # read and proves it (core/cli tests the same cases)
    def test_a_pass_taken_from_an_earlier_run_is_followed_there(self):
        import json
        with open(os.path.join(REPO, "core/cli/src/releases/reused_cases.json")) as fh:
            cases = json.load(fh)
        for c in cases:
            candidate = {"jobs": {(1, 1): c["jobs"]}, "ci": c["ci"],
                         "sources": {int(k): v for k, v in c["sources"].items()}}
            wrong = gate.reused_wrong(candidate, {c["path"]: {"id": 1}}, strict=False)
            self.assertEqual(bool(wrong), c["wrong"], (c["why"], wrong))
            # a full run leaves out nothing
            if c["jobs"][0]["steps"][0]["conclusion"] != "skipped":
                self.assertTrue(gate.reused_wrong(candidate, {c["path"]: {"id": 1}}, strict=True), c["why"])

    def test_the_gate_refuses_a_skip_it_cannot_follow(self):
        f = facts()
        queue = f["candidates"][0]
        jobs = next(iter(queue["jobs"].values()))
        jobs.append({"name": "passed", "conclusion": "success", "runner_name": "r",
                     "steps": [{"name": "reused 7 linux: " + "1" * 40, "conclusion": "success"}]})
        self.assertIn("taken from run 7", gate.judge(f, REV))

    def test_every_required_check_passed_on_its_push_to_main(self):
        self.assertIsNone(gate.judge(facts(), REV))

    def test_pending_failed_cancelled_or_missing_refuse(self):
        for status, conclusion in [("in_progress", None), ("queued", None), ("completed", "failure"),
                                   ("completed", "cancelled"), ("completed", "skipped")]:
            f = facts()
            f["candidates"][0]["check_runs"][1] = check_run("os-required", 20, status, conclusion)
            self.assertIsNotNone(gate.judge(f, REV), (status, conclusion))
            f = facts()
            f["candidates"][0]["runs"][0] = run(gate.FLOOR[0], 1, status, conclusion)
            self.assertIsNotNone(gate.judge(f, REV), (status, conclusion))
        f = facts()
        f["candidates"][0]["check_runs"] = [k for k in f["candidates"][0]["check_runs"] if k["name"] != "storage-required"]
        self.assertIn("storage-required: no run", gate.judge(f, REV))

    def test_only_the_queues_own_dispatch_of_its_commit_counts(self):
        # each of these fails without its binding in of_queue
        for over in [{"event": "push"}, {"event": "pull_request"}, {"head_branch": "main"}, {"head_branch": "queue/8"},
                     {"head_branch": "other"}, {"triggering_actor": {"login": "David-Bascom05"}},
                     {"display_title": f"app queue/base {'9' * 40}"}, {"display_title": "app"},
                     {"head_repository": {"full_name": "someone/Commonty"}}, {"repository": {"full_name": "someone/Commonty"}},
                     {"head_sha": "d" * 40}, {"head_sha": REV}]:
            f = facts()
            f["candidates"][0]["runs"] = [run(p, i + 1, **over) for i, p in enumerate(gate.FLOOR)]
            self.assertIsNotNone(gate.judge(f, REV), over)

    def test_only_a_merge_the_queue_made_is_released(self):
        # an admin merge, or any commit the queue did not make, is never
        # released by itself, whatever runs exist for it
        cases = {
            "not a merge": lambda f: f["merge"].update(parents=[BASE]),
            "no queue commit": lambda f: f.update(candidates=[]),
            "another tree": lambda f: f["candidates"][0]["queue"].update(tree="9" * 40),
            "other parents": lambda f: f["candidates"][0]["queue"].update(parents=[BASE, "9" * 40]),
            "parents swapped": lambda f: f["candidates"][0]["queue"].update(parents=[HEAD, BASE]),
            "another head named": lambda f: f["candidates"][0]["queue"].update(
                message=f["candidates"][0]["queue"]["message"].replace(f"Queue-Head: {HEAD}", "Queue-Head: " + "9" * 40)),
            "another base named": lambda f: f["candidates"][0]["queue"].update(
                message=f["candidates"][0]["queue"]["message"].replace(f"Queue-Base: {BASE}", "Queue-Base: " + "9" * 40)),
            "no pull request named": lambda f: f["candidates"][0]["queue"].update(
                message=f["candidates"][0]["queue"]["message"].replace("Queue-PR: 7", "")),
        }
        for name, change in cases.items():
            f = facts()
            change(f)
            self.assertIsNotNone(gate.judge(f, REV), name)
        self.assertIsNone(gate.judge(facts(), REV))

    def test_an_admin_merge_before_a_green_queue_merge_breaks_the_chain(self):
        f = facts()
        f["before"] = {"merge": {"sha": BASE, "tree": "8" * 40, "parents": ["9" * 40, "7" * 40]},
                       "candidates": [], "full": None, "before": fully_tested("9" * 40, "6" * 40)}
        why = gate.judge(f, REV)
        self.assertIn(f"breaks at {BASE}", why)
        self.assertIn("gh workflow run $w.yml --ref main", why)
        # a full run of the very commit released closes it
        f["full"] = full_runs(REV)
        self.assertIsNone(gate.judge(f, REV))
        # a full run of another commit does not
        f["full"] = full_runs("9" * 40)
        self.assertIsNotNone(gate.judge(f, REV))
        # nor a run on main at it that names a base, or is not on main
        for over in [{"display_title": f"app queue/base {BASE}"}, {"head_branch": "queue/7"}, {"event": "push"},
                     {"head_repository": {"full_name": "someone/Commonty"}}]:
            f["full"] = full_runs(REV)
            for r in f["full"]["runs"]:
                r.update(over)
            self.assertIsNotNone(gate.judge(f, REV), over)

    def test_no_fully_tested_commit_refuses(self):
        f = facts()
        f["before"] = None
        self.assertIn("no fully tested commit", gate.judge(f, REV))
        # a chain that is not main's first parents
        f = facts()
        f["before"] = fully_tested(HEAD, "9" * 40)
        self.assertIsNotNone(gate.judge(f, REV))

    def test_a_base_that_is_not_a_full_commit_id_is_refused(self):
        for base in ("main", BASE[:12], BASE.upper()):
            f = facts()
            q = f["candidates"][0]["queue"]
            q["message"] = q["message"].replace(f"Queue-Base: {BASE}", f"Queue-Base: {base}")
            for r in f["candidates"][0]["runs"]:
                r["display_title"] = r["display_title"].replace(BASE, base)
            self.assertIsNotNone(gate.judge(f, REV), base)
        # the title exactly: nothing before or after it
        for title in (f"app queue/base {BASE} ", f"xapp queue/base {BASE}", f"app  queue/base {BASE}"):
            f = facts()
            f["candidates"][0]["runs"][0]["display_title"] = title
            self.assertIsNotNone(gate.judge(f, REV), title)

    def test_a_skipped_floor_job_counts_only_in_a_chain_beside_changes(self):
        def skipped(f, changes=True):
            c = f["candidates"][0]
            for k in c["check_runs"]:
                if k["name"] == "tests":
                    k["conclusion"] = "skipped"
            if changes:
                c["check_runs"].append(check_run("changes", 50, id=50_003))
            return f
        self.assertIsNone(gate.judge(skipped(facts()), REV))
        self.assertIsNotNone(gate.judge(skipped(facts(), changes=False), REV), "no changes job")
        f = skipped(facts())
        f["before"] = {"merge": {"sha": BASE, "tree": "8" * 40, "parents": ["9" * 40]}, "candidates": [], "full": None}
        self.assertIsNotNone(gate.judge(f, REV), "no chain")
        # a full run leaves out nothing
        f = facts()
        f["before"]["full"]["check_runs"] = [dict(k, conclusion="skipped") if k["name"] == "tests" else k
                                             for k in f["before"]["full"]["check_runs"]]
        f["before"]["full"]["check_runs"].append(dict(check_run("changes", 1050, id=1050_003), head_sha=BASE))
        self.assertIsNotNone(gate.judge(f, REV), "a full run that skipped a floor job")

    def test_vm_is_required_like_the_rest_of_the_floor(self):
        # no vm run of the queue commit, or its gate failed
        f = facts()
        f["candidates"][0]["runs"] = [r for r in f["candidates"][0]["runs"] if not r["path"].endswith("vm.yml")]
        self.assertIn("vm.yml: no run", gate.judge(f, REV))
        f = facts()
        f["candidates"][0]["check_runs"] = [dict(k, conclusion="failure") if k["name"] == "vm-required" else k
                                            for k in f["candidates"][0]["check_runs"]]
        self.assertIsNotNone(gate.judge(f, REV))
        # a full run with a red VM test, its gate notwithstanding
        f = facts()
        f["before"]["full"]["check_runs"] = [dict(k, conclusion="failure") if k["name"] == "vm (boot)" else k
                                             for k in f["before"]["full"]["check_runs"]]
        self.assertIsNotNone(gate.judge(f, REV))
        # the advisory Windows tests failing changes nothing
        f = facts()
        f["before"]["full"]["jobs"][(106, 1)].append(job("vm-windows (windows-install)", "failure", id=7))
        f["before"]["full"]["check_runs"].append(dict(check_run("vm-windows (windows-install)", 1060, conclusion="failure",
                                                                id=7), head_sha=BASE))
        self.assertIsNone(gate.judge(f, REV))
        # but a failed job of any other name is a failed attempt
        f["before"]["full"]["jobs"][(106, 1)].append(job("vm (windows-install)", "failure", id=8))
        self.assertIsNotNone(gate.judge(f, REV))

    def test_no_vm_test_needed_is_right_only_in_a_chain(self):
        def unneeded(c):
            c["check_runs"] = [k for k in c["check_runs"] if not k["name"].startswith("vm (")]
            c["check_runs"].append(dict(check_run("changes", 60, id=60_003), head_sha=c["check_runs"][0]["head_sha"]))
        f = facts()
        unneeded(f["candidates"][0])
        self.assertIsNone(gate.judge(f, REV))
        f = facts()
        f["candidates"][0]["check_runs"] = [k for k in f["candidates"][0]["check_runs"] if not k["name"].startswith("vm (")]
        self.assertIsNotNone(gate.judge(f, REV), "without a changes job that passed")
        # a full run that ran no VM test closes nothing
        f = facts()
        full = f["before"]["full"]
        full["check_runs"] = [k for k in full["check_runs"] if not k["name"].startswith("vm (")]
        full["check_runs"].append(dict(check_run("changes", 1060, id=1060_003), head_sha=BASE))
        self.assertIn("vm.yml vm (*): no run", gate.judge(f, REV))

    def test_a_merge_that_tested_one_part_alone_needs_a_complete_run(self):
        link = {"merge": {"parents": ["a" * 40, "b" * 40], "tree": "t"}, "candidates": []}
        link["candidates"] = [{"queue": {"sha": "e" * 40, "tree": "t", "parents": link["merge"]["parents"],
                                         "message": f"Queue-Base: {'a' * 40}\nQueue-Head: {'b' * 40}\nQueue-PR: 1"},
                               "jobs": {(1, 1): [{"name": "part-only", "conclusion": "success"}]}}]
        self.assertEqual(gate.judge_link(link, set()), "its queue run tested the changed part alone")
        link["candidates"][0]["jobs"][(1, 1)][0]["conclusion"] = "skipped"
        self.assertNotIn("part alone", gate.judge_link(link, set()) or "")

    def test_a_matrix_of_the_floor_s_job_is_that_job(self):
        self.assertTrue(gate.is_job("tests (false, scale)", "tests"))
        self.assertTrue(gate.is_job("tests", "tests"))
        self.assertFalse(gate.is_job("tests-other", "tests"))

    def test_one_bound_queue_commit_that_passed_is_enough(self):
        f = facts()
        failing = facts()["candidates"][0]
        failing["runs"][0]["conclusion"] = "failure"
        f["candidates"] = [failing, facts()["candidates"][0]]
        self.assertIsNone(gate.judge(f, REV))
        f["candidates"] = [failing]
        self.assertIsNotNone(gate.judge(f, REV))

    def test_a_pull_requests_or_a_forks_run_does_not_count(self):
        for over in [{"event": "pull_request"}, {"head_branch": "other"},
                     {"head_repository": {"full_name": "someone/Commonty"}}, {"head_sha": "d" * 40}]:
            f = facts()
            f["candidates"][0]["runs"] = [run(p, i + 1, **over) for i, p in enumerate(gate.FLOOR)]
            self.assertIsNotNone(gate.judge(f, REV), over)
        # a required check that passed in another suite (a pull request's)
        f = facts()
        f["candidates"][0]["check_runs"][0] = check_run("app-required", 999)
        self.assertIsNotNone(gate.judge(f, REV))

    def test_the_newest_run_of_a_workflow_decides(self):
        f = facts()
        f["candidates"][0]["runs"].append(run(gate.FLOOR[0], 50, "completed", "failure"))
        self.assertIsNotNone(gate.judge(f, REV))
        f = facts()
        f["candidates"][0]["runs"].insert(0, run(gate.FLOOR[0], 0, "completed", "failure"))
        self.assertIsNone(gate.judge(f, REV))

    def test_only_a_commit_on_main_with_protection(self):
        f = facts()
        f["compared"] = {"status": "diverged"}
        self.assertIn("not on main", gate.judge(f, REV))
        f = facts()
        f["tags"].append({"ref": "refs/tags/main"})
        self.assertIsNotNone(gate.judge(f, REV))
        f = facts()
        f["branch"] = {"protected": False}
        with self.assertRaises(gate.Refused):
            gate.judge(f, REV)

    def test_with_only_the_queues_check_required_the_floors_gate_jobs_decide(self):
        # main's protection since 2026-12-21 names queue-tested alone, which
        # is set on pull requests' heads and never on main's commits
        f = facts()
        f["branch"]["protection"]["required_status_checks"] = {
            "contexts": ["queue-tested"], "checks": [{"context": "queue-tested", "app_id": 15368}]}
        self.assertIsNone(gate.judge(f, REV))
        for gone in ["app-required", "os-required", "proofs-required", "cargo-deny", "storage-required"]:
            f = facts()
            f["branch"]["protection"]["required_status_checks"] = {"contexts": ["queue-tested"], "checks": []}
            f["candidates"][0]["check_runs"] = [c for c in f["candidates"][0]["check_runs"] if c["name"] != gone]
            self.assertIn(f"{gone}: no run", gate.judge(f, REV))
        f = facts()
        f["branch"]["protection"]["required_status_checks"] = {"contexts": ["queue-tested"], "checks": []}
        f["candidates"][0]["check_runs"][0] = check_run("app-required", 10, "completed", "failure")
        self.assertIsNotNone(gate.judge(f, REV))

    def test_a_commit_id_is_whole(self):
        with self.assertRaises(gate.Refused):
            gate.check(None, "abc; rm -rf /")


class OsPlan(unittest.TestCase):
    def setUp(self):
        self.m = load_os()
        self.release = {"counter": 9, "created": 1000, "boxes": {"a": {}, "b": {}}}

    def test_once_a_night(self):
        go, why = self.m.decide(self.release, 1000 + 3600, 20, True, {}, {})
        self.assertFalse(go)
        self.assertIn("1 h ago", why)

    def test_nothing_changed_for_boxes_is_no_release(self):
        same = {"a": "/nix/store/x", "b": "/nix/store/y"}
        self.assertFalse(self.m.decide(self.release, 10**6, 20, True, same, dict(same))[0])
        go, why = self.m.decide(self.release, 10**6, 20, True, same, {"a": "/nix/store/x", "b": "/nix/store/z"})
        self.assertTrue(go)
        self.assertIn("b", why)
        self.assertTrue(self.m.decide(self.release, 10**6, 20, True, same, {"a": "/nix/store/x"})[0])

    def test_boxes_that_do_not_trust_the_key_get_nothing_signed_with_it(self):
        go, why = self.m.decide(self.release, 10**6, 20, False, {}, {"a": "1"})
        self.assertFalse(go)
        self.assertIn("do not trust the CD key", why)


class Budget(unittest.TestCase):
    def setUp(self):
        import importlib.util

        spec = importlib.util.spec_from_file_location("budget", os.path.join(os.path.dirname(os.path.abspath(__file__)), "budget.py"))
        self.b = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.b)

    def test_a_day_past_half_or_on_pace_is_burned(self):
        quiet = {"workerRequests": 10_000}
        self.assertEqual(self.b.burning(quiet, 0.5), [])
        self.assertTrue(self.b.burning({"workerRequests": 97_700}, 0.9))
        self.assertTrue(self.b.burning({"rowsWritten": 50_000}, 0.9))
        # 30% at 06:00 UTC is on pace for 120%
        self.assertTrue(self.b.burning({"kvWrites": 300}, 0.25))
        # not judged on pace in the first two hours
        self.assertEqual(self.b.burning({"kvWrites": 30}, 0.02), [])

    def test_the_same_limits_as_the_alerts_worker(self):
        import re

        with open(os.path.join(REPO, "workers/alerts/worker.js")) as f:
            js = f.read()
        block = js[js.index("export const FREE = {") : js.index("};", js.index("export const FREE = {"))]
        limits = {k: int(v.replace("_", "")) for k, v in re.findall(r"(\w+): ([\d_]+)", block)}
        self.assertEqual(limits, self.b.FREE)

    def test_totals_from_graphql(self):
        data = {"viewer": {"accounts": [{"w": [{"sum": {"requests": 5}}, {"sum": {"requests": 7}}],
                                         "o": [], "p": [{"sum": {"duration": 1, "rowsRead": 2, "rowsWritten": 3, "inboundWebsocketMsgCount": 40}}],
                                         "k": [{"dimensions": {"actionType": "read"}, "sum": {"requests": 9}},
                                               {"dimensions": {"actionType": "write"}, "sum": {"requests": 4}}]}]}}
        t = self.b.totals(data)
        self.assertEqual((t["workerRequests"], t["objectRequests"], t["kvReads"], t["kvWrites"]), (12, 2, 9, 4))


class Holds(unittest.TestCase):
    def setUp(self):
        import importlib.util

        spec = importlib.util.spec_from_file_location("holds", os.path.join(os.path.dirname(os.path.abspath(__file__)), "holds.py"))
        self.h = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.h)

    def comment(self, date, login="github-actions[bot]", body="Held, day 1 of 2"):
        return {"created_at": f"{date}T05:00:00Z", "user": {"login": login}, "body": body}

    def test_held_days_count_only_consecutive_days_and_only_the_train(self):
        c = self.comment
        self.assertEqual(self.h.held_days([], "2026-12-21"), 1)
        self.assertEqual(self.h.held_days([c("2026-12-20")], "2026-12-21"), 2)
        self.assertEqual(self.h.held_days([c("2026-12-18")], "2026-12-21"), 1)
        # someone else's comments, or the train's other words, never count
        self.assertEqual(self.h.held_days([c("2026-12-20", login="attacker")], "2026-12-21"), 1)
        self.assertEqual(self.h.held_days([c("2026-12-20", body="Room again")], "2026-12-21"), 1)
        # many holds in one day are one day
        self.assertEqual(self.h.held_days([c("2026-12-21"), c("2026-12-21")], "2026-12-21"), 1)

    def test_the_cap_fires_however_many_comments_the_issue_has(self):
        old = [self.comment(f"2026-11-{d:02d}") for d in range(1, 29) for _ in range(6)]
        recent = [self.comment("2026-12-20")]
        self.assertGreater(len(old), 100)
        # only comments from CAP days back are asked for, so the count holds
        self.assertEqual(self.h.since("2026-12-21"), "2026-12-19T00:00:00Z")
        asked = [c for c in old + recent if c["created_at"] >= self.h.since("2026-12-21")]
        self.assertEqual(self.h.held_days(asked, "2026-12-21"), 2)
        self.assertTrue(self.h.decide(self.h.held_days(asked, "2026-12-21"))[0])

    def test_one_hold_comment_a_day(self):
        self.assertFalse(self.h.said_today([self.comment("2026-12-20")], "2026-12-21"))
        self.assertTrue(self.h.said_today([self.comment("2026-12-21")], "2026-12-21"))
        self.assertFalse(self.h.said_today([self.comment("2026-12-21", login="someone")], "2026-12-21"))

    def test_a_hold_is_capped(self):
        self.assertFalse(self.h.decide(1)[0])
        go, said = self.h.decide(self.h.CAP)
        self.assertTrue(go)
        self.assertIn("goes ahead", said)
        self.assertTrue(self.h.decide(self.h.CAP + 5)[0])

    def test_past_the_hold_the_budget_is_not_asked(self):
        class Never:
            account = "a"

            def ask_graphql(self, *_):
                raise AssertionError("asked Cloudflare's usage past the hold")

        for override in ("urgent", "cap"):
            self.assertEqual(workers.budget_hold(Never(), "users", override), [])
        with self.assertRaises(AssertionError):
            workers.budget_hold(Never(), "users", "")


class Declaration(unittest.TestCase):
    def setUp(self):
        self.declared, self.fleet = workers.load(REPO)

    def test_every_worker_says_where_its_code_is_and_how_to_tell_it_answers(self):
        for name, w in self.declared["workers"].items():
            self.assertTrue(w.get("health"), name)
            self.assertTrue("build" in w or w.get("modules"), name)
            for m in w.get("modules", []):
                self.assertTrue(os.path.isfile(os.path.join(REPO, m["path"])), m["path"])
            names = [b["name"] for b in w["bindings"]] + w["secrets"]
            self.assertEqual(len(names), len(set(names)), name)
            self.assertNotIn(workers.DEPLOYED, names)
            for spec in w["bindings"]:
                if spec["type"] == "plain_text":
                    sources = [k for k in ("text", "fleet", "boxes", "keep", "version") if k in spec]
                    self.assertEqual(len(sources), 1, (name, spec["name"]))
                if "fleet" in spec:
                    self.assertIn(spec["fleet"], self.fleet, (name, spec["name"]))

    def test_every_binding_resolves_from_the_repository(self):
        live = {"text": json.dumps({"release_keys": [], "admin_keys": [], "pins": ["kept"]}), "destination_address": "x@y"}
        for name, w in self.declared["workers"].items():
            for spec in w["bindings"]:
                if spec.get("version"):
                    continue
                sent, decided = workers.resolve(spec, self.fleet, REPO, live)
                self.assertEqual(sent["name"], spec["name"])
                self.assertNotIn("destination_address", decided)

    def test_every_worker_deployed_by_its_own_script_is_named_unmanaged(self):
        # the train fails on any Worker in the account it does not know
        # (commonty-crash and commonty-site held it back, 2026-12-22)
        import re
        declared, _ = workers.load(REPO)
        known = {w["script"] for w in declared["workers"].values()} | set(declared.get("unmanaged", {}))
        folder = os.path.join(REPO, "workers")
        for d in sorted(os.listdir(folder)):
            script = os.path.join(folder, d, "deploy.sh")
            if not os.path.exists(script):
                continue
            with open(script) as f:
                m = re.search(r"^name=(\S+)$", f.read(), re.M)
            self.assertIsNotNone(m, f"{d}/deploy.sh names no Worker (name=...)")
            self.assertIn(m.group(1), known, f"{m.group(1)} ({d}/deploy.sh) is not in fleet/workers.json")

    def test_kept_values_never_come_from_nowhere(self):
        spec = {"type": "send_email", "name": "MAIL", "keep": ["destination_address"]}
        with self.assertRaises(workers.Refused):
            workers.resolve(spec, self.fleet, REPO, None)
        with self.assertRaises(workers.Refused):
            workers.resolve(spec, self.fleet, REPO, {"type": "send_email", "name": "MAIL"})

    def test_deployment_keeps_its_pins_and_takes_its_keys_from_fleet_json(self):
        spec = {"type": "plain_text", "name": "DEPLOYMENT", "keep": ["text"], "json_fleet": {"release_keys": "releaseKeys"}}
        live = {"text": json.dumps({"control": 1, "release_keys": ["old"], "pins": [{"home": "kept"}]})}
        sent, decided = workers.resolve(spec, self.fleet, REPO, live)
        doc = json.loads(sent["text"])
        self.assertEqual(doc["release_keys"], self.fleet["releaseKeys"])
        self.assertEqual(doc["pins"], [{"home": "kept"}])
        self.assertEqual(list(doc), ["control", "release_keys", "pins"])
        # a pinned box's home is emptied, and nothing else of it; the field
        # stays for the controller before this one, and is not made up
        live = {"text": json.dumps({"pins": [{"node": {"id": 1, "home": "house"}, "origins": {}}]})}
        sent, _ = workers.resolve(spec, self.fleet, REPO, live)
        self.assertEqual(json.loads(sent["text"])["pins"], [{"node": {"id": 1, "home": ""}, "origins": {}}])
        live = {"text": json.dumps({"pins": [{"node": {"id": 1}}]})}
        sent, _ = workers.resolve(spec, self.fleet, REPO, live)
        self.assertEqual(json.loads(sent["text"])["pins"], [{"node": {"id": 1}}])
        self.assertNotIn("text", decided)

    def test_cis_release_key_reaches_no_worker_that_cannot_check_provenance(self):
        ci = [" ".join(k.split()[:2]) for k in self.fleet["releaseProvenance"]["keys"]]
        self.assertTrue(ci)
        self.assertFalse(any(" ".join(k.split()[:2]) in ci for k in self.fleet["releaseKeysPeople"]))
        for name, w in self.declared["workers"].items():
            for spec in w["bindings"]:
                fields = [spec.get("fleet")] + list(spec.get("json_fleet", {}).values())
                self.assertNotIn("releaseKeys", fields, (name, spec["name"]))
                self.assertNotEqual(spec.get("fleet"), "releaseKeysCi", (name, spec["name"]))
                if spec.get("fleet") == "releaseProvenance":
                    # the alerts Worker, which takes CI's releases only as the train announced them
                    self.assertEqual((name, spec["name"]), ("alerts", "CI_RELEASE_RULE"))
        # the controller gets CI's rule whole, which it checks provenance with
        dep = next(s for s in self.declared["workers"]["controller"]["bindings"] if s["name"] == "DEPLOYMENT")
        self.assertEqual(dep["json_fleet"]["provenance"], "releaseProvenance")

    def test_a_secret_the_worker_runs_without_is_said_and_never_fails(self):
        import contextlib
        import io
        users = self.declared["workers"]["users"]
        self.assertNotIn("ALLOWANCE_SEED", users["secrets"])
        self.assertIn("ALLOWANCE_SEED", users["optional_secrets"])

        class Quiet:
            def ask(self, method, path):
                return {"schedules": [], "result": []} if "schedules" in path else [] if path == "workers/domains" else {}

        def checked(secrets):
            live = [workers.resolve(s, self.fleet, REPO, None)[0] for s in users["bindings"]] + [{"type": "secret_text", "name": n} for n in secrets]
            said = io.StringIO()
            with contextlib.redirect_stdout(said):
                wrong = workers.check(Quiet(), "users", users, self.fleet, REPO, {"bindings": live, "compatibility_date": users["compatibility_date"]})
            return [w for w in wrong if "secret" in w], said.getvalue()

        wrong, said = checked(users["secrets"])
        self.assertEqual(wrong, [])
        self.assertIn("::notice", said)
        self.assertIn("ALLOWANCE_SEED is not set", said)
        # set, nothing is said; one it cannot run without, or one nobody
        # declared, still fails
        self.assertEqual(checked(users["secrets"] + ["ALLOWANCE_SEED"]), ([], ""))
        self.assertTrue(checked(["ALLOWANCE_SEED"])[0])
        self.assertTrue(checked(users["secrets"] + ["OTHER"])[0])

    def test_the_storage_worker_does_not_go_back_once_boxes_took_dated_lists(self):
        storage = self.declared["workers"]["storage"]
        code = storage["no_way_back"][0]["code"].encode()
        older, newer = [("storage/worker.js", b"// 0.46", "js")], [("storage/worker.js", b"x " + code, "js")]

        def never(url):
            raise AssertionError("asked")

        def away(url):
            raise OSError("no answer")

        # code that dates its list goes out whatever the live one does
        workers.no_way_back("storage", storage, newer, never)
        # code that does not: before any dated list was served, and not after
        workers.no_way_back("storage", storage, older, lambda url: {"boxes": []})
        with self.assertRaisesRegex(workers.Refused, "NOT DEPLOYED.*no box would accept any other box"):
            workers.no_way_back("storage", storage, older, lambda url: {"boxes": [], "at": 1, "mark": "m", "sig": "s"})
        with self.assertRaisesRegex(workers.Refused, "could not be read"):
            workers.no_way_back("storage", storage, older, away)
        # no other Worker is asked anything
        workers.no_way_back("mail", self.declared["workers"]["mail"], older, never)

    def test_fleet_lists_join_by_line(self):
        spec = {"type": "plain_text", "name": "K", "fleet": "adminKeys", "end": "\n"}
        sent, _ = workers.resolve(spec, {"adminKeys": ["a", "b"]}, REPO, None)
        self.assertEqual(sent["text"], "a\nb\n")

    def test_box_keys(self):
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(os.path.join(d, "fleet/boxes"))
            for n, k in [("b", "K2\n"), ("a", "K1")]:
                with open(os.path.join(d, f"fleet/boxes/{n}.key"), "w") as f:
                    f.write(k)
            self.assertEqual(workers.box_keys(d), '{"a":{"tpm":"K1"},"b":{"tpm":"K2"}}')

    def test_migrations_only_from_the_tag_cloudflare_has(self):
        w = {"migrations": [{"tag": "v1", "new_sqlite_classes": ["A"]}, {"tag": "v2", "new_sqlite_classes": ["B"]}]}
        self.assertIsNone(workers.migrations(w, "v2"))
        self.assertEqual(workers.migrations(w, "v1"), {"old_tag": "v1", "new_tag": "v2", "steps": [{"new_sqlite_classes": ["B"]}]})
        self.assertEqual(len(workers.migrations(w, None)["steps"]), 2)
        with self.assertRaises(workers.Refused):
            workers.migrations(w, "v9")

    def test_the_digest_follows_code_and_repository_settings_only(self):
        w = self.declared["workers"]["unlock"]
        files = [("worker.js", b"x", "application/javascript+module")]
        one = workers.digest(w, files, [{"name": "A", "text": "1"}])
        self.assertEqual(one, workers.digest(w, list(files), [{"name": "A", "text": "1"}]))
        self.assertNotEqual(one, workers.digest(w, [("worker.js", b"y", files[0][2])], [{"name": "A", "text": "1"}]))
        self.assertNotEqual(one, workers.digest(w, files, [{"name": "A", "text": "2"}]))

    def test_the_train_keeps_no_logs(self):
        # tests/no-addresses.sh reads the same words in every deploy
        with open(os.path.join(REPO, ".github/release/workers.py")) as f:
            text = f.read().replace(" ", "")
        self.assertIn('"observability":{"enabled":False}', text)
        self.assertIn('"logpush":False', text)


if __name__ == "__main__":
    unittest.main()


class Workflow(unittest.TestCase):
    """What the threat list asks of release.yml (docs/design/repository-ci.md)"""

    def setUp(self):
        with open(os.path.join(REPO, ".github/workflows/release.yml")) as f:
            self.text = f.read()
        self.lines = self.text.splitlines()

    def test_every_action_is_pinned_to_a_commit(self):
        import re

        uses = [l.split("uses:", 1)[1].strip() for l in self.lines if "uses:" in l and not l.strip().startswith("#")]
        self.assertTrue(uses)
        for u in uses:
            self.assertRegex(u, r"^[\w.-]+/[\w.-]+@[0-9a-f]{40}(\s|$)", u)
        self.assertFalse(re.search(r"uses:\s*\./", self.text), "no local actions: they come from the commit built")

    def test_no_pull_request_trigger_and_no_permissions_by_default(self):
        on = self.text[self.text.index("\non:") : self.text.index("\npermissions:")]
        self.assertNotIn("pull_request", on)
        # a push to main alone: never a tag's, never another branch's
        self.assertEqual(on.count("push:"), 1)
        push = on[on.index("push:"):]
        self.assertTrue(push.startswith("push:\n    branches: [main]\n"), push[:60])
        self.assertNotIn("tags", on)
        self.assertIn("\npermissions: {}\n", self.text)

    def test_only_the_two_jobs_that_need_them_name_the_secrets_environment(self):
        import re

        jobs = re.split(r"\n  (?=[a-z][\w-]*:\n)", self.text[self.text.index("\njobs:") :])
        named = sorted(j.split(":", 1)[0] for j in jobs if "environment: release" in j)
        self.assertEqual(named, ["os", "workers"])
        for j in jobs:
            if "secrets." in j:
                self.assertIn("environment: release", j)

    def test_no_expression_is_written_into_a_shell_script(self):
        inside, indent = False, 0
        for n, line in enumerate(self.lines, 1):
            stripped = line.lstrip()
            depth = len(line) - len(stripped)
            if inside and stripped and depth <= indent:
                inside = False
            if inside:
                self.assertNotIn("${{", line, f"release.yml line {n}: an expression in a script; pass it through env")
            if stripped.startswith("run:") or stripped.startswith("- run:"):
                inside, indent = True, depth
                self.assertNotIn("${{", line, f"release.yml line {n}")

    def test_the_train_starts_on_a_merge_and_waits_for_no_run_of_main(self):
        # main runs no CI: the queue's run of the merged tree is over before
        # the merge, so the train starts on the push itself
        on = self.text[self.text.index("\non:\n"):self.text.index("\npermissions:")]
        self.assertIn("  push:\n    branches: [main]", on)
        self.assertNotIn("workflow_run", self.text)

    def test_only_an_urgent_dispatch_deploys_past_the_budget_and_a_plain_one_stays_dry(self):
        self.assertIn("urgent:\n        description:", self.text)
        self.assertIn("type: boolean\n        default: false", self.text)
        self.assertIn("(github.event_name == 'workflow_dispatch' && !inputs.urgent) && '--dry-run'", self.text)
        self.assertIn("if: steps.budget.outputs.override != 'hold'", self.text)
        # every hold is said, by both jobs
        self.assertEqual(self.text.count("holds.py held --what"), 2)

    def test_boxes_check_what_the_workflow_attests(self):
        """fleet.json's provenance rule names this very workflow, trigger and environment"""
        with open(os.path.join(REPO, "fleet/fleet.json")) as f:
            p = json.load(f)["releaseProvenance"]
        self.assertEqual(p["workflow"], "https://github.com/David-Bascom05/Commonty/.github/workflows/release.yml")
        self.assertEqual(p["ref"], "refs/heads/main")
        self.assertEqual(p["triggers"], ["schedule"])
        self.assertEqual(p["environment"], "release")
        self.assertIn("attest-build-provenance", self.text)
        self.assertIn("schedule:", self.text)
