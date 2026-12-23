"""vm.yml's gate, and the order its tests start in.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""

import importlib.util
import json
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
    def gate(self, passed=("a", "b"), **env):
        base = {"CHANGES": "success", "NEEDED": "true", "VM": "success", "TOTAL": '["a","b"]',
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
            self.assertFalse(self.gate(VM=result), result)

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

    def test_every_vm_test_once_in_the_file_s_order(self):
        env = {k: v for k, v in os.environ.items() if not k.startswith(("GH_", "GITHUB_"))}
        out = dict(line.split("=", 1) for line in subprocess.run(
            [sys.executable, "-I", str(GITHUB / "vm-order.py")], capture_output=True, text=True, env=env,
            check=True).stdout.splitlines())
        checks, windows = json.loads(out["checks"]), json.loads(out["windows"])
        read = self.m.checks((GITHUB.parent / "tests/default.nix").read_text())
        self.assertEqual(sorted(checks + windows), sorted(n for n, vm in read.items() if vm))
        self.assertEqual(len(set(checks)), len(checks))
        times = json.loads((GITHUB / "vm-times.json").read_text())
        self.assertEqual(checks, self.m.order(sorted(checks, key=list(read).index), times))
        # a name that is no test any more goes from the file
        self.assertLessEqual(set(times), set(checks))


if __name__ == "__main__":
    unittest.main()
