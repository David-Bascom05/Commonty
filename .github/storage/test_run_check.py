import os
from pathlib import Path
import subprocess
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "run-check.sh"


class RunCheckTests(unittest.TestCase):
    def run_check(self, *, name="storage", amd=False, result=0, eval_result=0, check="storage"):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            nix = root / "nix"
            nix.write_text('''#!/bin/bash
echo "$1" >> "$CALLS"
if [ "$1" = eval ]; then
  echo "$TEST_NAME"
  exit "$EVAL_RESULT"
fi
echo 'test failed; cache rate limit exceeded' >&2
exit "$TEST_RESULT"
''')
            grep = root / "grep"
            grep.write_text('#!/bin/bash\nexit "$AMD_RESULT"\n')
            nix.chmod(0o755)
            grep.chmod(0o755)
            calls = root / "calls"
            summary = root / "summary"
            env = dict(os.environ, PATH=f"{root}:{os.environ['PATH']}", CHECK=check,
                       TEST_NAME=name, TEST_RESULT=str(result), EVAL_RESULT=str(eval_result),
                       AMD_RESULT="0" if amd else "1", CALLS=str(calls), GITHUB_STEP_SUMMARY=str(summary))
            run = subprocess.run(["bash", str(SCRIPT)], env=env, text=True, capture_output=True)
            return run, calls.read_text().splitlines() if calls.exists() else [], summary.read_text() if summary.exists() else ""

    def test_success_runs_once(self):
        run, calls, _ = self.run_check()
        self.assertEqual(run.returncode, 0)
        self.assertEqual(calls, ["eval", "build"])

    def test_cache_warning_cannot_erase_test_failure(self):
        run, calls, _ = self.run_check(result=42)
        self.assertEqual(run.returncode, 42)
        self.assertEqual(calls, ["eval", "build"])

    def test_unsuitable_vm_runner_is_inconclusive(self):
        run, calls, summary = self.run_check(name="vm-test-run-storage", amd=True)
        self.assertNotEqual(run.returncode, 0)
        self.assertEqual(calls, ["eval"])
        self.assertIn("INCONCLUSIVE", summary)
        self.assertIn("no correctness result", summary)

    def test_non_vm_checks_still_run_on_amd(self):
        run, calls, _ = self.run_check(amd=True)
        self.assertEqual(run.returncode, 0)
        self.assertEqual(calls, ["eval", "build"])

    def test_evaluation_failure_does_not_start_test(self):
        run, calls, _ = self.run_check(eval_result=7)
        self.assertEqual(run.returncode, 7)
        self.assertEqual(calls, ["eval"])

    def test_invalid_name_rejected_before_invoking_nix(self):
        run, calls, _ = self.run_check(check="storage; true")
        self.assertNotEqual(run.returncode, 0)
        self.assertEqual(calls, [])


if __name__ == "__main__":
    unittest.main()
