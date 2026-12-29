"""windows-lint.py: which crates it lints, that it asks what Windows' own job
asks, and the stand-in for the C compiler."""
import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

GITHUB = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(GITHUB))
spec = importlib.util.spec_from_file_location("windows_lint", GITHUB / "windows-lint.py")
lint = importlib.util.module_from_spec(spec)
spec.loader.exec_module(lint)


class WindowsLint(unittest.TestCase):
    def test_the_crates_of_the_files(self):
        for files, crates in (
            (["app/pages/src/attach.rs", "app/music/src/music.rs", "docs/design/app.md"], ["commonty-app-music", "commonty-app-pages"]),
            (["app/shared/pdf/tests/door.rs"], ["commonty-shared-pdf"]),
            (["app/pages/Cargo.toml"], ["commonty-app-pages"]),
            (["core/git/view/src/lib.rs"], ["commonty-git-view"]),  # the window is built on it
            (["core/git/remote/src/left_out.rs", "app/tauri/src/git.rs"], ["commonty-app", "commonty-git"]),
            (["core/vmm/src/lib.rs"], []),  # a box's alone
            (["app/web/app.js", "tests/default.nix", "os/none.rs"], []),
        ):
            self.assertEqual(lint.crates(files), crates, files)

    def test_another_rust_is_every_crate(self):
        self.assertEqual(lint.touched(["rust-toolchain.toml"]), sorted(lint.changes.DIRS))
        self.assertLess(set(lint.changes.DESKTOP), set(lint.crates(["rust-toolchain.toml"])))

    def test_it_asks_what_windows_own_job_asks(self):
        job = (GITHUB / "workflows/app.yml").read_text().split("\n  platforms-lint:\n")[1]
        self.assertIn('cargo clippy --keep-going "${p[@]}" --all-targets -- -D warnings\n', job)
        text = (GITHUB / "windows-lint.py").read_text()
        for part in ('"clippy", "--keep-going", *how', 'lint(["--all-targets"], own)', '"--", "-D", "warnings"'):
            self.assertIn(part, text)

    def test_the_stand_in_writes_what_is_asked_for(self):
        with tempfile.TemporaryDirectory() as d:
            for args, out in ((["-c", "a.c", "-o", "a.o"], "a.o"), (["-c", "-Fob.obj", "b.c"], "b.obj"),
                              (["-out:c.lib", "a.o"], "c.lib"), (["cq", "libd.a", "a.o"], "libd.a")):
                subprocess.run([GITHUB / "windows-cc.sh", *args], cwd=d, check=True)
                self.assertEqual((Path(d) / out).read_bytes(), b"")


if __name__ == "__main__":
    unittest.main()
