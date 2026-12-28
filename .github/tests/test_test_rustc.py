"""test-rustc.sh: which compiler calls it changes, and that it changes only the level."""
import os
import subprocess
import unittest

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WRAP = os.path.join(HERE, "test-rustc.sh")


def through(*args):
    out = subprocess.run([WRAP, "printf", "%s\\0", *args], capture_output=True, text=True, check=True).stdout
    return out.split("\0")[:-1]


class TestRustc(unittest.TestCase):
    def test_a_test_program_is_not_optimised(self):
        for path in ("core/git/box/tests/names.rs", "tests/names.rs", "/w/core/x/tests/deep/main.rs"):
            args = ["--crate-name", "names", path, "-C", "opt-level=1", "-C", "debug-assertions=on", "--test", "a b", ""]
            want = [a.replace("opt-level=1", "opt-level=0") for a in args]
            self.assertEqual(through(*args), want)

    def test_all_else_is_as_asked(self):
        for args in (["core/git/box/src/lib.rs", "-C", "opt-level=1"],
                     ["core/git/box/src/lib.rs", "-C", "opt-level=1", "--test"],
                     ["core/tests/kit/src/lib.rs", "-C", "opt-level=1", "--test"],
                     ["core/git/box/tests/names.rs", "-C", "opt-level=1"],
                     ["core/storage/tests/sim.rs", "-C", "opt-level=3", "--test"],
                     ["-vV"]):
            self.assertEqual(through(*args), args)

    def test_a_failed_compile_fails(self):
        self.assertEqual(subprocess.run([WRAP, "false", "--test", "tests/x.rs"]).returncode, 1)

    def test_both_jobs_that_build_tests_use_it(self):
        with open(os.path.join(HERE, "workflows/app.yml"), encoding="utf-8") as f:
            steps = f.read().split("- name: The tests, built")[1:]
        self.assertEqual(len(steps), 2)
        for s in steps:
            self.assertIn("test-rustc.sh", s.split("cargo test --no-run")[0])


if __name__ == "__main__":
    unittest.main()
