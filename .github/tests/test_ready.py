"""ready.py: what a change asks for, that each check is the one CI makes, and
that a red one is said and ends red."""
import contextlib
import io
import sys
import unittest
from pathlib import Path
from unittest import mock

GITHUB = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(GITHUB))
import ready

ALWAYS = ["the scripts' tests", "api.txt"]
DOOR, WINDOWS, ANDROID = "a locked app's calls (doortest.rs)", "Windows' lint", "Android's lint"


def names(*files):
    return [c[0] for group in ready.checks(list(files)) for c in group]


class Ready(unittest.TestCase):
    def test_only_what_the_change_touches(self):
        for files, more in (
            (["docs/design/app.md"], []),
            (["app/web/app.js"], ["the pages' tests", DOOR]),  # a page sends an action the table lacks
            (["app/device/src/device.rs"], [DOOR, WINDOWS, ANDROID]),
            (["core/git/view/src/lib.rs"], [DOOR, WINDOWS, ANDROID]),  # the window reads it
            (["core/storage/store/Cargo.toml"], ["Cargo.nix", DOOR, WINDOWS, ANDROID]),
            (["Cargo.nix"], ["Cargo.nix"]),
            ([".github/runner/setup.sh"], ["the tests of .github/runner"]),
        ):
            self.assertCountEqual(names(*files), ALWAYS + more, files)

    def test_androids_lint_is_the_jobs_own(self):
        command, env = ready.android("/x")
        job = (GITHUB / "workflows/app.yml").read_text().split("\n  android:\n")[1]
        crates = [w for w in job.split("-- $DENY")[0].split() if w.startswith("commonty-app")]
        self.assertGreater(len(crates), 10)
        self.assertEqual([c for c in command if c.startswith("commonty-app")], crates)
        self.assertEqual(command[-3:], ["--", "-D", "warnings"])
        self.assertNotIn("\\", command)
        for name in ("WRY_ANDROID_PACKAGE", "TAURI_ANDROID_PACKAGE_UNESCAPED", "WRY_ANDROID_LIBRARY"):
            self.assertIn(f"{name}={env[name]}", job)

    def test_a_red_check_is_told(self):
        red = []
        with contextlib.redirect_stdout(io.StringIO()) as out:
            ready.run("good", [sys.executable, "-c", ""], {}, red)
            ready.run("bad", [sys.executable, "-c", "import os; exit(os.environ['WHY'])"], {"WHY": "a fault"}, red)
            ready.run("none", ["/no/such/program"], {}, red)  # not checked is not ready
        self.assertEqual([name for name, _ in red], ["bad", "none"])
        self.assertIn("a fault", red[0][1])
        self.assertIn("not checked", red[1][1])
        self.assertRegex(out.getvalue(), r"ok  good .*\nRED bad .*\nRED none ")

    def test_it_ends_as_its_checks_do(self):
        for code, word in ((0, "\nready: "), (1, "\nnot ready: ")):
            one = [("one", [sys.executable, "-c", f"exit({code})"], {})]
            with mock.patch.object(ready, "checks", return_value=(one, [])), mock.patch.object(ready.windows, "changed", return_value=[]), \
                 mock.patch.object(ready.subprocess, "run", side_effect=self.no_git(ready.subprocess.run)), \
                 contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(ready.main(), code)
            self.assertIn(word, out.getvalue())

    def no_git(self, run):
        """git says a clean branch that has main's commits; rustup is not asked"""
        def stand_in(command, **kw):
            if command[0] == "git":
                return mock.Mock(stdout={"rev-list": "0", "rev-parse": "abc"}.get(command[1], ""))
            return None if command[0] == "rustup" else run(command, **kw)
        return stand_in


if __name__ == "__main__":
    unittest.main()
