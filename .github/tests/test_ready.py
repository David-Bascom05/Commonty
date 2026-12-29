"""ready.py: what a change asks for, that each check is the one CI makes, and
that a red one is said and ends red."""
import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

GITHUB = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(GITHUB))
import ready

ALWAYS = ["the scripts' tests", "api.txt"]
DOOR, LINUX, WINDOWS, ANDROID = "a locked app's calls (doortest.rs)", "Linux' lint", "Windows' lint", "Android's lint"


SETTINGS = "every app's settings"


def names(*files):
    return [c[0] for group in ready.checks(list(files)) for c in group]


class Ready(unittest.TestCase):
    def test_only_what_the_change_touches(self):
        for files, more in (
            (["docs/design/app.md"], []),
            (["app/web/app.js"], ["the pages' tests", SETTINGS, DOOR]),  # a page sends an action the table lacks
            (["app/device/src/device.rs"], [DOOR, LINUX, WINDOWS, ANDROID]),
            (["core/git/view/src/lib.rs"], [DOOR, LINUX, WINDOWS, ANDROID]),  # the window reads it
            (["core/storage/store/Cargo.toml"], ["Cargo.nix", DOOR, LINUX, WINDOWS, ANDROID]),
            (["core/vmm/src/lib.rs"], [LINUX]),  # a box's alone
            (["rust-toolchain.toml"], [DOOR, LINUX, WINDOWS, ANDROID]),
            (["Cargo.nix"], ["Cargo.nix"]),
            ([".github/runner/setup.sh"], ["the tests of .github/runner"]),
        ):
            with mock.patch.object(ready.shutil, "which", lambda b: b):
                self.assertCountEqual(names(*files), ALWAYS + more, files)
            with mock.patch.object(ready.shutil, "which", lambda b: None):
                self.assertNotIn(SETTINGS, names(*files))

    def test_a_changed_crate_of_core_is_linted_itself(self):
        # what the window's own lint did not say of core/git/remote turned a group red
        for of in ready.checks(["core/git/remote/src/left_out.rs"])[1]:
            if of[0] in (LINUX, ANDROID):
                at = of[1].index("commonty-git")
                self.assertEqual((of[1][at - 1], of[1][-3:]), ("-p", ["--", "-D", "warnings"]), of[0])
        self.assertEqual(ready.windows.crates(["core/git/remote/src/left_out.rs"]), ["commonty-git"])
        self.assertNotIn("commonty-vmm", ready.android("/x", ["core/vmm/src/lib.rs"])[0])

    def test_another_rust_is_told_before_anything_runs(self):
        with tempfile.TemporaryDirectory() as d:
            for named, wrong in (("1.2.3", True), (None, False)):
                here = ready.subprocess.run(["rustc", "-V"], cwd=GITHUB.parent, capture_output=True, text=True).stdout.split()[1]
                Path(d, "rust-toolchain.toml").write_text(f'[toolchain]\nchannel = "{named or here}"\n')
                with mock.patch.object(ready.subprocess, "run", return_value=mock.Mock(stdout=f"rustc {here} (abc)")):
                    self.assertEqual(bool(ready.other_rust(d)), wrong)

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

    def test_it_builds_in_its_own_folder_alone(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d).resolve()
            main, mine = d / "main", d / "main/wt/mine"  # one may be inside another
            (mine / "target/debug").mkdir(parents=True)
            (d / "main/target/debug").mkdir(parents=True)
            trees = [str(main), str(mine), str(d / "mine-too")]
            own = mine / "target"
            for asked in (own, main / "target", d / "else", d / "main/wt/mine-too/target"):
                self.assertEqual(ready.own_target(mine, asked, trees), (own, None), asked)
            self.assertEqual(ready.own_target(mine, own / "deeper", trees)[0], own / "deeper")
            made = own / "debug/app.d"
            made.write_text(f"{own}/debug/app: {mine}/app/a.rs {main}/.git/HEAD {mine}/app/b.rs")
            self.assertIsNone(ready.own_target(mine, own, trees)[1])
            for other in trees[::2]:
                made.write_text(f"{own}/debug/app: {mine}/app/a.rs {other}/app/a.rs")
                self.assertIn(f"holds a build of {other}:", ready.own_target(mine, own, trees)[1])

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

    def test_the_tip_is_tried_with_this_branch(self):
        # each alone keeps to the number that both together go over
        with tempfile.TemporaryDirectory() as d:
            here, sh = Path(d, "here"), lambda *a, at="here": ready.subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@localhost", *a], cwd=Path(d, at), check=True, capture_output=True, text=True).stdout.strip()
            sh("init", "-q", "--bare", "-b", "main", "far", at=".")
            sh("clone", "-q", "far", "here", at=".")
            def put(branch, start, **files):
                sh("checkout", "-q", "-B", branch, *start)
                for name, text in files.items():
                    (here / name).write_text(text)
                sh("add", "-A"); sh("commit", "-qm", branch); sh("push", "-q", "origin", branch)
                return sh("rev-parse", "HEAD")
            main = put("main", [], a="1\n", b="1\n")
            self.assertIsNone(ready.tip(sh))
            put("handoff/tip-9", [main], b="9\n")
            newest = put("handoff/tip-10", [main], b="10\n")
            put("mine", [main], a="2\n")
            self.assertEqual(ready.tip(sh), ("handoff/tip-10", newest))
            with mock.patch.object(ready.units, "ROOT", here):
                self.assertEqual(ready.joined(sh, newest, f"{d}/both"), [])
                self.assertEqual([Path(d, "both", f).read_text() for f in "ab"], ["2\n", "10\n"])
                self.assertEqual((here / "b").read_text(), "1\n")
                put("mine", [], b="3\n")
                self.assertEqual(ready.joined(sh, newest, f"{d}/apart"), ["b"])
            sh("checkout", "-q", newest)
            self.assertIsNone(ready.tip(sh))  # it is in here already

    def test_every_script_test_runs_on_the_join(self):
        first, rest = ready.scripts(GITHUB.parent)
        self.assertEqual(first, ["test_web"])
        self.assertEqual({*first, *rest, "test_ready"}, {p.stem for p in (GITHUB / "tests").glob("test_*.py")})

    def test_it_ends_as_its_checks_do(self):
        for code, word in ((0, "\nready: "), (1, "\nnot ready: ")):
            one = [("one", [sys.executable, "-c", f"import os; exit({code} if os.environ['CARGO_TARGET_DIR'] == '{GITHUB.parent}/target' else 2)"], {})]
            with mock.patch.object(ready, "checks", return_value=(one, [])), mock.patch.object(ready.windows, "changed", return_value=[]), \
                 mock.patch.object(ready.subprocess, "run", side_effect=self.no_git(ready.subprocess.run)), \
                 mock.patch.dict(ready.os.environ), mock.patch.object(ready, "other_rust", return_value=None), \
                 contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(ready.main(), code)
            self.assertIn(word, out.getvalue())

    def no_git(self, run):
        """git says a clean branch that has main's commits; rustup is not asked, cargo names a folder elsewhere"""
        def stand_in(command, **kw):
            if command[0] == "git":
                return mock.Mock(stdout={"rev-list": "0", "rev-parse": "abc"}.get(command[1], ""))
            if command[0] == "cargo":
                return mock.Mock(stdout='{"target_directory": "/elsewhere/target"}')
            return None if command[0] == "rustup" else run(command, **kw)
        return stand_in


if __name__ == "__main__":
    unittest.main()
