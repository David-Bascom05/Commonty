"""vm.yml's gate on a proven tree, and the order its tests start in.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""

import importlib.util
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
                "TREE": "t" * 40, "MAIN": "false", "LIST": "success", "VM": "success"}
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

    def test_no_times_keeps_the_order(self):
        self.assertEqual(self.m.order(["x", "a", "m"], {}), ["x", "a", "m"])


if __name__ == "__main__":
    unittest.main()
