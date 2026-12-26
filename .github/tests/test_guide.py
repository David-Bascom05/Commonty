#!/usr/bin/env python3
# The guides (docs/guide) against the app's screens, run with node.
#   python3 -B .github/tests/test_guide.py
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


class Guide(unittest.TestCase):
    def test_the_guides(self):
        r = subprocess.run(["node", "--test", "tests/web/guide.test.mjs"], cwd=ROOT, capture_output=True, text=True, timeout=60)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)


if __name__ == "__main__":
    unittest.main()
