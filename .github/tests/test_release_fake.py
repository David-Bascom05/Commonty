"""Both release gates (.github/release/gate.py, core/cli/src/releases/checks.rs)
and the release tests' stand-in GitHub (tests/updates/github.py) name the same
workflows, and each is there."""
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]


class Same(unittest.TestCase):
    def test_the_workflows_are_the_same(self):
        said = {f: re.findall(r'"(\w+)"', re.search(p, (ROOT / f).read_text(), re.M).group(1)) for f, p in {
            ".github/release/gate.py": r"^WORKFLOWS = \[(.*)\]",
            "tests/updates/github.py": r"^WORKFLOWS = \[(.*)\]",
            "core/cli/src/releases/checks.rs": r"^pub const REQUIRED: &\[&str\] = &\[(.*)\]"}.items()}
        first, *rest = said.values()
        self.assertEqual(rest, [first, first])
        for name in first:
            self.assertTrue((ROOT / f".github/workflows/{name}.yml").exists(), name)


if __name__ == "__main__":
    unittest.main()
