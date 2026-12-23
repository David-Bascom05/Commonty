"""The release tests' stand-in GitHub (tests/updates/github.py) reports every
workflow and job the release gate asks for. It fell behind twice (2026-12-22:
the four release VM tests failed for a day on a rule it did not know).

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""

import ast
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]


def constant(path, name):
    for node in ast.parse((ROOT / path).read_text()).body:
        if isinstance(node, ast.Assign) and node.targets[0].id == name:
            return ast.literal_eval(node.value)
    raise AssertionError(f"{path} has no {name}")


class Fake(unittest.TestCase):
    def test_it_answers_what_the_gates_ask(self):
        # every attempt's check runs, and each attempt's jobs (2026-12-22: the
        # gates read GitHub's job data to set aside attempts given no machine)
        fake = (ROOT / "tests/updates/github.py").read_text()
        self.assertIn(r"/actions/runs/(\d+)/attempts/(\d+)/jobs", fake)
        for gate, text in (("gate.py", (ROOT / ".github/release/gate.py").read_text()),
                           ("checks.rs", (ROOT / "core/cli/src/releases/checks.rs").read_text())):
            self.assertIn("check-runs?filter=all", text, gate)
            self.assertIn("/attempts/", text, gate)

    def test_it_knows_the_whole_floor(self):
        fake = constant("tests/updates/github.py", "WORKFLOWS")
        jobs = {j for js in fake.values() for j in js}
        checks = (ROOT / "core/cli/src/releases/checks.rs").read_text()

        def rust(name):
            return set(re.findall(r'"([^"]+)"', re.search(rf"pub const {name}: [^=]+= &\[(.*?)\];", checks, re.S).group(1)))

        files = {f".github/workflows/{w}.yml" for w in fake}
        self.assertEqual(files, rust("REQUIRED"))
        self.assertEqual(files, set(constant(".github/release/gate.py", "FLOOR")))
        self.assertLessEqual(rust("FLOOR_CHECKS") | set(constant(".github/release/gate.py", "FLOOR_CHECKS")), jobs)
        must = re.search(r"pub const MUST_RUN: [^=]+= &\[(.*?)\];", checks, re.S).group(1)
        rust_must = {wf: re.findall(r'"([^"]+)"', names)
                     for wf, names in re.findall(r'"\.github/workflows/([a-z]+)\.yml", &\[([^\]]*)\]', must)}
        # both gates ask the same jobs to have run
        self.assertEqual(rust_must, {p.rsplit("/", 1)[-1][:-4]: v
                                     for p, v in constant(".github/release/gate.py", "MUST_RUN").items()})
        for wf, names in rust_must.items():
            for name in names:
                # "<id> (*)": any job of that matrix
                known = [j for j in fake[wf] if j == name or (name.endswith(" (*)") and j.startswith(name[:-2]))]
                self.assertTrue(known, f"{wf}: {name}")


if __name__ == "__main__":
    unittest.main()
