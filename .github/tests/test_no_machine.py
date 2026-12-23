#!/usr/bin/env python3
# The no-machine rule in .github/release/gate.py, which the merge queue and both release gates share,
# on the cases the Rust gate is tested on too. Run: python3 -B .github/tests/test_no_machine.py
import json
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(os.path.dirname(HERE), "release"))
from gate import classify  # noqa: E402

CASES = os.path.join(os.path.dirname(os.path.dirname(HERE)), "core/cli/src/releases/no_machine_cases.json")


class Cases(unittest.TestCase):
    def test_every_shared_case(self):
        with open(CASES) as f:
            cases = json.load(f)
        self.assertGreaterEqual(len(cases), 9)
        for c in cases:
            said, lost = classify(c["jobs"], c["gate"])
            self.assertEqual(said, c["want"], c["case"])
            if said == "no machine":
                self.assertTrue(lost, c["case"])


if __name__ == "__main__":
    unittest.main()
