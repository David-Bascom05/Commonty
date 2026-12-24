"""vm.yml's gate, and the order its tests start in.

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
import unittest.mock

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
    def gate(self, passed=("a", "b"), **env):
        base = {"CHANGES": "success", "NEEDED": "true", "VM": "success", "TOTAL": '["a","b"]',
                "FIXTURE": "success", "WAITING": "success", "ALONE_LIST": '["a"]',
                "FIXTURE_LIST": '["enrolled"]', "WAITING_LIST": '["b"]',
                "GITHUB_REPOSITORY": "o/r", "GITHUB_RUN_ID": "1", "GITHUB_RUN_ATTEMPT": "1"}
        with tempfile.TemporaryDirectory() as d:
            gh = pathlib.Path(d, "gh")
            gh.write_text("#!/bin/sh\nprintf '%s' \"$PASSED\"\n")
            gh.chmod(0o755)
            r = subprocess.run(["bash", "-e", "-c", gate_script()], capture_output=True, text=True,
                               env={**os.environ, **base, "PASSED": "".join(f"vm ({c})\n" for c in passed), **env,
                                    "PATH": f"{d}{os.pathsep}{os.environ['PATH']}"})
        return r.returncode == 0

    def test_every_test_needs_a_job_that_passed(self):
        self.assertTrue(self.gate())
        self.assertFalse(self.gate(passed=("a",)))
        self.assertFalse(self.gate(passed=()))
        # a name is the whole of it
        self.assertFalse(self.gate(passed=("a", "bb")))
        for result in ("failure", "cancelled", "skipped"):
            for job in ("VM", "FIXTURE", "WAITING"):
                self.assertFalse(self.gate(**{job: result}), (job, result))
        # skipped is well only for a job with no test
        self.assertTrue(self.gate(WAITING="skipped", WAITING_LIST="[]"))
        self.assertFalse(self.gate(WAITING="failure", WAITING_LIST="[]"))

    def test_no_list_is_no_pass(self):
        for total in ("", "[]", "nonsense"):
            self.assertFalse(self.gate(TOTAL=total), total)

    def test_a_change_no_vm_test_reads(self):
        self.assertTrue(self.gate(NEEDED="false", VM="skipped", passed=(), TOTAL=""))

    def test_a_failed_changes_job_fails(self):
        self.assertFalse(self.gate(CHANGES="failure"))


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

    def test_a_test_s_time_is_its_longest_successful_job_in_the_last_runs(self):
        # vm.yml's times job, its jq as the workflow runs it
        import shutil
        if not shutil.which("jq"):
            self.skipTest("no jq")
        text = (GITHUB / "workflows/vm.yml").read_text()
        prog = "\n".join(line[10:] for line in text[text.index("<<'JQ'\n") + 7:text.index("          JQ\n")].splitlines())

        def job(name, minutes, conclusion="success"):
            return {"name": name, "conclusion": conclusion,
                    "started_at": "2026-12-23T01:00:00Z", "completed_at": f"2026-12-23T01:{minutes:02d}:00Z"}
        jobs = [job("vm (a)", 20), job("vm (b)", 2), job("changes", 1), job("vm-required", 0),
                # b the same as main in one run, built in another; a failed there; c cancelled
                job("vm (a)", 50, "failure"), job("vm (b)", 30), job("vm (c)", 5, "cancelled"), job("vm (d (x))", 4)]
        out = subprocess.run(["jq", "-cs", prog], input="\n".join(json.dumps(j) for j in jobs),
                             capture_output=True, text=True, check=True).stdout
        self.assertEqual(json.loads(out), {"a": 20 * 60, "b": 30 * 60, "d (x)": 4 * 60})
        self.assertEqual(json.loads(subprocess.run(["jq", "-cs", prog], input="", capture_output=True, text=True,
                                                   check=True).stdout), {})

    def test_times_from_the_times_job_over_the_file_s(self):
        with unittest.mock.patch.dict(os.environ, {"VM_TIMES": '{"a": 1200, "bad": "x", "neg": -1}'}):
            self.assertEqual(self.m.from_env(), {"a": 1200})
        for junk in ("", "not json", "[1, 2]"):
            with unittest.mock.patch.dict(os.environ, {"VM_TIMES": junk}):
                self.assertEqual(self.m.from_env(), {}, junk)
        # the job's seconds over the file's minutes; the file's where it has none
        self.assertEqual(self.m.times_of({"a": 1200}, {"a": 5, "z": 3}), {"a": 1200, "z": 180})

    def test_vm_yml_uses_sixteen_machines_and_the_token_meets_no_code(self):
        text = (GITHUB / "workflows/vm.yml").read_text()
        self.assertEqual(re.findall(r"max-parallel: (\d+)", text), ["12", "2", "4", "1"])
        times = text[text.index("\n  times:\n"):text.index("\n  changes:\n")]
        self.assertIn("actions: read", times)
        self.assertNotIn("checkout", times)
        changes = text[text.index("\n  changes:\n"):text.index("\n  vm:\n")]
        self.assertIn("VM_TIMES: ${{ needs.times.outputs.times }}", changes)
        self.assertNotIn("token", changes)
        # the queue dispatches vm.yml last, so the other workflows' jobs start first
        import ast
        tree = ast.parse((GITHUB / "queue.py").read_text())
        gates = next(ast.literal_eval(n.value) for n in tree.body
                     if isinstance(n, ast.Assign) and getattr(n.targets[0], "id", "") == "GATES")
        self.assertEqual(list(gates)[-1], "vm.yml")

    def test_the_tests_that_start_from_a_box_wait_for_it_but_the_longest(self):
        rest = ["enrolled-test-build", "long", "a", "enrolled", "b", "c"]
        fixtures, waiting, alone = self.m.shared(rest, {"long", "a", "c"})
        self.assertEqual(fixtures, ["enrolled-test-build", "enrolled"])
        self.assertEqual(waiting, ["a", "c"])
        self.assertEqual(alone, ["long", "b"])
        # no job makes a box: nothing waits
        self.assertEqual(self.m.shared(["a", "b"], {"b"}), ([], [], ["a", "b"]))
        body = (GITHUB.parent / "tests/default.nix").read_text()
        self.assertGreaterEqual(self.m.from_enrolled(body), {"unlock", "releases-restart", "rollout", "alerts"})

    def test_every_vm_test_once_in_the_file_s_order(self):
        env = {k: v for k, v in os.environ.items() if not k.startswith(("GH_", "GITHUB_"))}
        out = dict(line.split("=", 1) for line in subprocess.run(
            [sys.executable, "-I", str(GITHUB / "vm-order.py")], capture_output=True, text=True, env=env,
            check=True).stdout.splitlines())
        checks, windows = json.loads(out["checks"]), json.loads(out["windows"])
        read = self.m.checks((GITHUB.parent / "tests/default.nix").read_text())
        self.assertEqual(sorted(checks + windows), sorted(n for n, vm in read.items() if vm))
        # the three jobs' lists are the tests, each once
        parts = [n for k in ("fixtures", "waiting", "alone") for n in json.loads(out[k])]
        self.assertEqual(sorted(parts), sorted(checks))
        self.assertEqual(json.loads(out["fixtures"]).count("enrolled-test-build"), 1)
        self.assertEqual(len(set(checks)), len(checks))
        times = {n: m * 60 for n, m in json.loads((GITHUB / "vm-times.json").read_text()).items()}
        self.assertEqual(checks, self.m.order(sorted(checks, key=list(read).index), times))
        # a name that is no test any more goes from the file
        self.assertLessEqual(set(times), set(checks))


if __name__ == "__main__":
    unittest.main()
