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
        for wf, names in re.findall(r'"\.github/workflows/([a-z]+)\.yml", &\[([^\]]*)\]', must):
            self.assertLessEqual(set(re.findall(r'"([^"]+)"', names)), set(fake[wf]))


if __name__ == "__main__":
    unittest.main()
