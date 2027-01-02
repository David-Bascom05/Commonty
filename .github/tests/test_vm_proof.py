"""The gate jobs, <workflow>-required: a left-out job passes, anything else
but a pass fails. The step is run as GitHub would.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""
import itertools
import pathlib
import re
import subprocess
import unittest

WORKFLOWS = pathlib.Path(__file__).resolve().parents[1] / "workflows"


class Gate(unittest.TestCase):
    def gate(self, name, changes, *results):
        text = (WORKFLOWS / f"{name}.yml").read_text()
        text = text[text.index(f"\n  {name}-required:\n"):]
        text = text[text.index("        run: |\n") + len("        run: |\n"):]
        script = "\n".join(line[10:] for line in text.splitlines()[:2])
        return subprocess.run(["bash", "-e", "-c", script], capture_output=True, env={
            "PATH": "/usr/bin:/bin", "CHANGES": changes, "RESULTS": " ".join((changes, *results))}).returncode == 0

    def test_only_a_pass_or_a_left_out_job_passes(self):
        for name in ("app", "os", "proofs", "storage", "vm"):
            self.assertTrue(self.gate(name, "success", "success", "success"), name)
            self.assertTrue(self.gate(name, "success", "skipped", "skipped"), name)
            for bad in ("failure", "cancelled"):
                self.assertFalse(self.gate(name, "success", "success", bad), name)
                # no plan: what was skipped was never asked about
                self.assertFalse(self.gate(name, bad, "skipped"), name)
            self.assertFalse(self.gate(name, "skipped", "skipped"), name)

    def asked(self, name, *results, cancelled=False):
        """whether GitHub starts the gate job, by its own condition"""
        text = (WORKFLOWS / f"{name}.yml").read_text()
        said = re.search(rf"\n  {name}-required:\n    if: \$\{{\{{ (.*) \}}\}}\n", text).group(1)
        for a, b in ((r"contains\(needs\.\*\.result, ('\w+')\)", r"(\1 in results)"), (r"needs\.changes\.result", "results[0]"),
                     (r"!cancelled\(\)", "not cancelled"), (r"&&", "and"), (r"\|\|", "or")):
            said = re.sub(a, b, said)
        return eval(said, {"__builtins__": {}}, {"results": results, "cancelled": cancelled})

    def test_it_takes_a_machine_for_every_run_it_fails_and_no_other(self):
        ends = ("success", "failure", "cancelled", "skipped")
        for name in ("app", "os", "proofs", "storage", "vm"):
            for results in itertools.product(ends, repeat=3):
                self.assertEqual(self.asked(name, *results), not self.gate(name, *results), (name, results))
            # nothing waits once the run is cancelled, whose own result says so
            self.assertFalse(self.asked(name, "success", "cancelled", cancelled=True), name)


if __name__ == "__main__":
    unittest.main()
