"""The gate jobs, <workflow>-required: a left-out job passes, anything else
but a pass fails. The step is run as GitHub would.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""
import pathlib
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


if __name__ == "__main__":
    unittest.main()
