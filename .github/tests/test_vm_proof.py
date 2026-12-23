"""vm.yml's gate on a proven tree, and the order its tests start in.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""

import importlib.util
import os
import pathlib
import subprocess
import sys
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
                "MAIN": "false", "BASE": "c0ffee", "LIST": "success", "PLAN": "success", "EARLY": "success",
                "VM": "success", "TOTAL": '["a","b","c"]', "EARLY_RAN": '["a"]',
                "REST": '[{"check":"b","drv":"d"}]', "SKIPPED": '{"c":"url"}'}
        with tempfile.TemporaryDirectory() as d:
            out = os.path.join(d, "out")
            open(out, "w").close()
            r = subprocess.run(["bash", "-e", "-c", gate_script()], capture_output=True, text=True,
                               env={**os.environ, **base, **env, "GITHUB_OUTPUT": out, "RUNNER_TEMP": d})
            proved = "prove=true" in open(out).read()
        return r.returncode == 0, proved

    ALL = {"EARLY_RAN": '["a","b","c"]', "REST": "[]", "SKIPPED": "{}", "VM": "skipped", "BASE": ""}
    NONE = {"PLAN": "skipped", "EARLY": "skipped", "VM": "skipped", "BASE": ""}

    def test_main_on_a_proven_tree_passes_without_running_and_proves_nothing_new(self):
        self.assertEqual(self.gate(MAIN="true", PROVEN="true", **self.NONE), (True, False))

    def test_a_merge_the_queue_did_not_test_runs_everything_on_main(self):
        self.assertEqual(self.gate(MAIN="true", **self.NONE)[0], False)
        self.assertEqual(self.gate(MAIN="true", **dict(self.ALL, EARLY="success")), (True, True))
        self.assertEqual(self.gate(MAIN="true", **dict(self.ALL, EARLY="failure"))[0], False)

    def test_only_main_may_pass_on_a_proof(self):
        self.assertEqual(self.gate(MAIN="false", PROVEN="true", **self.NONE)[0], False)

    def test_the_queue_proves_what_it_ran_and_what_did_not_change(self):
        self.assertEqual(self.gate(), (True, True))
        for name in ("VM", "EARLY"):
            for result in ("failure", "cancelled", "skipped"):
                self.assertEqual(self.gate(**{name: result})[0], False, (name, result))
        self.assertEqual(self.gate(LIST="failure", PLAN="skipped", VM="skipped")[0], False)
        self.assertEqual(self.gate(PLAN="failure", VM="skipped")[0], False)

    def test_every_test_is_accounted_for_exactly_once(self):
        self.assertEqual(self.gate(TOTAL='["a","b","c","d"]')[0], False)
        self.assertEqual(self.gate(SKIPPED='{"c":"url","a":"url"}')[0], False)
        self.assertEqual(self.gate(SKIPPED="{}")[0], False)
        self.assertEqual(self.gate(REST="", VM="skipped")[0], False)
        self.assertEqual(self.gate(TOTAL="")[0], False)

    def test_only_a_queue_run_leaves_a_test_out(self):
        # no commit to compare with, so nothing can have been left out
        self.assertEqual(self.gate(BASE="")[0], False)

    def test_a_change_no_vm_test_reads_proves_its_tree_only_on_a_proven_base(self):
        skipped = dict(NEEDED="false", LIST="skipped", PLAN="skipped", EARLY="skipped", VM="skipped")
        self.assertEqual(self.gate(**skipped), (True, False))
        self.assertEqual(self.gate(**skipped, BASE_PROVEN="true"), (True, True))

    def test_a_failed_changes_job_fails(self):
        self.assertEqual(self.gate(CHANGES="failure")[0], False)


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

    def test_a_passed_job_counts_whatever_became_of_its_run(self):
        def job(name, conclusion, end):
            return {"name": f"vm ({name})", "conclusion": conclusion,
                    "started_at": "2026-12-22T00:00:00Z", "completed_at": end}

        def api(path):
            if "/workflows/vm.yml/runs?" in path:
                self.assertNotIn("status=", path)
                return {"workflow_runs": [{"id": 2, "conclusion": "cancelled"}, {"id": 1, "conclusion": "failure"}]}
            if "/runs/2/" in path:
                return {"jobs": [job("a", "success", "2026-12-22T00:01:00Z"),
                                 job("b", "cancelled", "2026-12-22T00:09:00Z")]}
            return {"jobs": [job("a", "success", "2026-12-22T00:05:00Z"), job("b", "success", "2026-12-22T00:02:00Z")]}

        self.m.api = api
        self.assertEqual(self.m.durations(), {"a": 60, "b": 120})

    def test_no_times_keeps_the_order(self):
        self.assertEqual(self.m.order(["x", "a", "m"], {}), ["x", "a", "m"])

    def test_the_times_given_order_it_without_a_token(self):
        env = {k: v for k, v in os.environ.items() if not k.startswith(("GH_", "GITHUB_"))}
        r = subprocess.run([sys.executable, "-I", str(GITHUB / "vm-order.py"), '["a","b"]', '{"a":1,"b":9}'],
                           capture_output=True, text=True, env=env, check=True)
        self.assertEqual(r.stdout.strip(), '["b","a"]')


if __name__ == "__main__":
    unittest.main()
