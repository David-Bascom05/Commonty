"""test-rustc.rs: which compiler calls it changes, and that it changes only the level."""
import os
import re
import subprocess
import tempfile
import tomllib
import unittest

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MADE = tempfile.TemporaryDirectory()
WRAP = subprocess.run([os.path.join(HERE, "test-rustc.sh")], env={**os.environ, "RUNNER_TEMP": MADE.name, "RUNNER_OS": ""},
                      capture_output=True, text=True, check=True).stdout.strip()


def through(*args):
    out = subprocess.run([WRAP, "printf", "%s\\0", *args], capture_output=True, text=True, check=True).stdout
    return out.split("\0")[:-1]


class TestRustc(unittest.TestCase):
    def test_a_test_program_is_not_optimised(self):
        for path in ("core/git/box/tests/names.rs", "tests/names.rs", "/w/core/x/tests/deep/main.rs", "tests\\names.rs", "D:\\a\\core\\x\\tests\\main.rs"):
            args = ["--crate-name", "names", path, "-C", "opt-level=1", "-C", "debug-assertions=on", "--test", "a b", ""]
            want = [a.replace("opt-level=1", "opt-level=0") for a in args]
            self.assertEqual(through(*args), want)

    def test_all_else_is_as_asked(self):
        for args in (["core/git/box/src/lib.rs", "-C", "opt-level=1"],
                     ["core/git/box/src/lib.rs", "-C", "opt-level=1", "--test"],
                     ["core/tests/kit/src/lib.rs", "-C", "opt-level=1", "--test"],
                     ["core/git/box/tests/names.rs", "-C", "opt-level=1"],
                     ["app\\files\\src\\tests\\deep.rs", "-C", "opt-level=1", "--test"],
                     ["core/storage/tests/sim.rs", "-C", "opt-level=3", "--test"],
                     ["-vV"]):
            self.assertEqual(through(*args), args)

    def test_arguments_in_a_file_too(self):
        # as cargo gives them where a command line would be too long
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "args")
            show = os.path.join(d, "show")
            with open(show, "w", encoding="utf-8") as f:
                f.write("#!/bin/sh\ncat \"${1#@}\"\n")
            os.chmod(show, 0o755)
            for level, want in (("1", "0"), ("3", "3")):
                asked = ["--test", "app\\files\\tests\\a b.rs", "-C", f"opt-level={level}", "", "last"]
                with open(path, "w", encoding="utf-8") as f:
                    f.write("\n".join(asked))
                got = subprocess.run([WRAP, show, "@" + path], capture_output=True, text=True, check=True).stdout
                self.assertEqual(got.split("\n"), [a.replace("level=" + level, "level=" + want) for a in asked])
            self.assertEqual(sorted(os.listdir(d)), ["args", "show"])

    def test_a_failed_compile_fails(self):
        self.assertEqual(subprocess.run([WRAP, "false", "--test", "tests/x.rs"]).returncode, 1)

    def test_every_crate_of_the_app_is_built_as_written(self):
        root = os.path.dirname(HERE)
        with open(os.path.join(root, "Cargo.toml"), "rb") as f:
            at = tomllib.load(f)["profile"]["test"]
        own = set()
        for d, dirs, files in os.walk(os.path.join(root, "app")):
            dirs[:] = [x for x in dirs if x not in ("target", "node_modules")]
            if "Cargo.toml" in files:
                with open(os.path.join(d, "Cargo.toml"), "rb") as f:
                    own |= {tomllib.load(f).get("package", {}).get("name")} - {None}
        self.assertEqual(at["opt-level"], 1)
        self.assertEqual({n for n, p in at["package"].items() if p == {"opt-level": 0}}, own, "Cargo.toml, profile.test.package")

    def test_both_jobs_that_build_tests_use_it(self):
        with open(os.path.join(HERE, "workflows/app.yml"), encoding="utf-8") as f:
            steps = f.read().split("- name: The tests, built")[1:]
        self.assertEqual(len(steps), 2)
        for s in steps:
            self.assertIn("test-rustc.sh", s.split("cargo test --no-run")[0])

    def test_the_apps_jobs_build_in_the_tests_profile_alone(self):
        # another profile compiles our crates a second time, a minute and more on Windows
        with open(os.path.join(HERE, "workflows/app.yml"), encoding="utf-8") as f:
            built = re.findall(r"^\s*(?:if .*then )?(cargo build\b.*)", f.read(), re.M)
        self.assertTrue(built)
        self.assertEqual([b for b in built if "--profile test " not in b], [])


if __name__ == "__main__":
    unittest.main()
