"""test-rustc.rs: which compiler calls it changes, and that it changes only the level."""
import os
import shutil
import subprocess
import tempfile
import unittest

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SOURCE = os.path.join(HERE, "test-rustc.rs")


@unittest.skipUnless(shutil.which("rustc") or os.environ.get("CI"), "no rustc")
class TestRustc(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.folder = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.folder.cleanup)
        cls.wrap = os.path.join(cls.folder.name, "test-rustc")
        subprocess.run(["rustc", "-D", "warnings", "-o", cls.wrap, SOURCE], check=True)

    def through(self, *args):
        out = subprocess.run([self.wrap, "printf", "%s\\0", *args], capture_output=True, text=True, check=True).stdout
        return out.split("\0")[:-1]

    def test_a_test_program_is_not_optimised(self):
        for path in ("core/git/box/tests/names.rs", "tests/names.rs", "/w/core/x/tests/deep/main.rs", "core\\x\\tests\\names.rs", "D:\\a\\core\\x\\tests\\names.rs"):
            args = ["--crate-name", "names", path, "-C", "opt-level=1", "-C", "debug-assertions=on", "--test", "a b", ""]
            want = [a.replace("opt-level=1", "opt-level=0") for a in args]
            self.assertEqual(self.through(*args), want)

    def test_all_else_is_as_asked(self):
        for args in (["core/git/box/src/lib.rs", "-C", "opt-level=1"],
                     ["core/git/box/src/lib.rs", "-C", "opt-level=1", "--test"],
                     ["core/tests/kit/src/lib.rs", "-C", "opt-level=1", "--test"],
                     ["core\\git\\box\\src\\lib.rs", "-C", "opt-level=1", "--test"],
                     ["core/git/box/tests/names.rs", "-C", "opt-level=1"],
                     ["@D:\\a\\arguments"],
                     ["core/storage/tests/sim.rs", "-C", "opt-level=3", "--test"],
                     ["-vV"]):
            self.assertEqual(self.through(*args), args)

    def test_a_failed_compile_fails(self):
        self.assertEqual(subprocess.run([self.wrap, "false", "--test", "tests/x.rs"]).returncode, 1)

    def test_the_jobs_that_build_tests_use_it_and_link_the_app_as_it_ships(self):
        with open(os.path.join(HERE, "workflows/app.yml"), encoding="utf-8") as f:
            text = f.read()
        steps = [s.split("\n      - ")[0] for s in text.split("- name: The tests, built")[1:]]
        self.assertEqual(len(steps), 2)
        for s in steps:
            before = s.split("cargo test --no-run")[0]
            self.assertIn("/.github/test-rustc.rs", before)
            self.assertIn("export RUSTC_WRAPPER=", before)
        # the other linker is for the tests alone, never the job's
        self.assertEqual([s.count("WINDOWS_MSVC_LINKER") for s in steps], [0, 1])
        self.assertEqual(text.count("WINDOWS_MSVC_LINKER"), 1)


if __name__ == "__main__":
    unittest.main()
