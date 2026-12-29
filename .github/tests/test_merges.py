"""merges.py, on a repository made here: what merges with main as it is now,
what does not and in which files, and that a doubt is never a yes."""
import contextlib
import io
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import merges

WHO = {f"GIT_{who}_{what}": "t@example.org" for who in ("AUTHOR", "COMMITTER") for what in ("NAME", "EMAIL")}


class Merges(unittest.TestCase):
    def setUp(self):
        there = tempfile.TemporaryDirectory()
        self.addCleanup(there.cleanup)
        self.d = Path(there.name)
        self.origin, before = self.d / "origin", os.getcwd()
        self.git("init", "-qb", "main", self.origin, at=self.d)
        self.commit("main", a="1\n", b="1\n")
        for n, files in {1: {"a": "2\n"}, 2: {"b": "2\n"}, 3: {"a": "3\n", "b": "3\n"}}.items():
            self.git("checkout", "-qb", f"p{n}", "main")
            self.commit(f"p{n}", **files)
            self.git("update-ref", f"refs/pull/{n}/head", f"p{n}")
        self.git("clone", "-q", self.origin, self.d / "mine", at=self.d)
        os.chdir(self.d / "mine")
        self.addCleanup(os.chdir, before)

    def git(self, *args, at=None):
        return subprocess.run(["git", *map(str, args)], cwd=at or self.origin, check=True, capture_output=True, text=True, env=os.environ | WHO).stdout.strip()

    def commit(self, branch, **files):
        self.git("symbolic-ref", "HEAD", f"refs/heads/{branch}")
        for name, text in files.items():
            (self.origin / name).write_text(text)
        self.git("add", "-A")
        self.git("commit", "-qm", branch)

    def said(self, *numbers):
        with contextlib.redirect_stdout(io.StringIO()) as out:
            code = merges.main(list(numbers))
        return code, out.getvalue()

    def test_a_head_is_told_once_main_moved_under_it(self):
        self.assertEqual(self.said(1, 2, 3)[0], 0)
        self.git("checkout", "-q", "main")
        self.commit("main", a="4\n")
        code, out = self.said(1, 2, 3)  # main is fetched, nobody asked for it
        self.assertEqual(code, 1)
        for n in (1, 3):
            self.assertIn(f"#{n} {self.git('rev-parse', f'p{n}')} no longer merges with main, in: a\n", out)
        self.assertIn(f"1 of 3 merge with main {self.git('rev-parse', 'main')}: #2\n", out)
        # nothing here changed
        self.assertEqual(self.git("status", "--porcelain", at=self.d / "mine"), "")

    def test_the_one_to_mend_for_many_is_named(self):
        # 4 and 5 are built on 1, 5 with a place of its own; 6 changes the same line by itself
        for n, on, files in ((4, "p1", {"c": "4\n"}), (5, "p4", {"b": "5\n"}), (6, "main", {"a": "6\n"})):
            self.git("checkout", "-qb", f"p{n}", on)
            self.commit(f"p{n}", **files)
            self.git("update-ref", f"refs/pull/{n}/head", f"p{n}")
        self.git("checkout", "-q", "main")
        self.commit("main", a="4\n", b="4\n")
        out = self.said(1, 2, 3, 4, 5, 6)[1]
        self.assertEqual([line for line in out.splitlines() if line.startswith("mend")], ["mend #1 first: its places are also in #4 #5"])
        # mended below and merged upwards, only what is its own is left
        self.git("checkout", "-q", "p1")
        self.git("merge", "-q", "-X", "ours", "main")
        for a, b in (("p4", "p1"), ("p5", "p4")):
            self.git("checkout", "-q", a)
            subprocess.run(["git", "merge", "-q", b], cwd=self.origin, capture_output=True, env=os.environ | WHO)
            if a == "p5":
                (self.origin / "b").write_text("5\n")
                self.git("add", "-A")
                self.git("commit", "-qm", "mended")
        for n in (1, 4, 5):
            self.git("update-ref", f"refs/pull/{n}/head", f"p{n}")
        self.assertEqual(self.said(1, 4, 5)[0], 0)

    def test_without_numbers_those_github_lists(self):
        with mock.patch.object(merges, "ready", return_value=[2]):
            self.assertIn("1 of 1 merge", self.said()[1])

    def test_a_doubt_is_no_yes(self):
        with self.assertRaisesRegex(SystemExit, "no such pull request: \\[9\\]"):
            self.said(1, 9)
        with self.assertRaisesRegex(SystemExit, "merge-tree"):
            merges.conflicts("main", "0" * 40)
        # a conflict git names no file for
        with mock.patch.object(merges, "git", return_value=mock.Mock(returncode=1, stdout="tree\n")):
            self.assertEqual(merges.conflicts("a", "b"), ["(git names no file)"])


if __name__ == "__main__":
    unittest.main()
