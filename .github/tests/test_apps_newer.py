"""The weekly job for the one-click apps (.github/apps_newer.py): takes what is
newer within a series, and nothing else"""

import contextlib
import io
import json
import pathlib
import sys
import unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / ".github"))
import apps_newer  # noqa: E402

TEXT = (ROOT / "app/computers/src/apps.json").read_text()
OLD = {(next(f[10:] for f in c["from"] if f.startswith("docker.io/")), c["tag"]): (c["image"], a["series"] + ".9") for a in json.loads(TEXT) for c in a["containers"]}
NEW = "sha256:" + "ab" * 32


class Newer(unittest.TestCase):
    def ask(self, **new):
        return lambda repo, tag: new.get(repo.split("/")[1].replace("-", "_"), OLD[repo, tag])

    def test_nothing_newer_changes_nothing(self):
        self.assertEqual(apps_newer.newer(TEXT, self.ask()), (TEXT, [], []))

    def test_a_newer_one_is_taken_in_each_app_that_has_it(self):
        text, said, _ = apps_newer.newer(TEXT, self.ask(mariadb=(NEW, "")))
        was, now = ({a["id"]: a for a in json.loads(t)} for t in (TEXT, text))
        changed = {i for i in was if was[i] != now[i]}
        self.assertEqual(changed, {"mariadb", "wordpress"})
        self.assertEqual(len(said), 2)
        for i in changed:
            self.assertEqual(now[i]["rev"], was[i]["rev"] + 1)
        self.assertEqual(now["wordpress"]["containers"][1], was["wordpress"]["containers"][1])
        self.assertEqual(text.count("\n"), TEXT.count("\n"))

    def test_another_series_is_named_and_left(self):
        for found in ("27.1.0", "260.1", ""):
            text, said, _ = apps_newer.newer(TEXT, self.ask(actual_server=(NEW, found)))
            self.assertEqual(text, TEXT)
            self.assertIn("left as it is", said[0])

    def test_one_that_cannot_be_asked_leaves_the_others(self):
        def ask(repo, tag):
            if "postgres" in repo:
                raise ValueError("no answer")
            return self.ask(freshrss=(NEW, "1.30.0"))(repo, tag)
        text, said, failed = apps_newer.newer(TEXT, ask)
        self.assertEqual((len(said), len(failed), text.count(NEW)), (1, 1, 1))

    def test_it_is_red_when_something_is_behind_or_was_not_answered(self):
        def none(repo, tag):
            raise ValueError("no answer")
        for ask, red, words in ((self.ask(), 0, "Nothing newer"), (self.ask(freshrss=(NEW, "1.30.0")), 1, "FreshRSS"), (none, 1, "could not ask for")):
            out = io.StringIO()
            hub = lambda repo: mock.Mock(newest=lambda tag: ask(repo, tag))
            with mock.patch.object(apps_newer, "Hub", hub), mock.patch.object(sys, "argv", ["apps_newer.py", "--check"]), contextlib.redirect_stdout(out):
                self.assertEqual(apps_newer.main(), red)
            self.assertIn(words, out.getvalue())

    def test_the_job_can_change_nothing(self):
        job = (ROOT / ".github/workflows/apps-newer.yml").read_text()
        self.assertIn("permissions:\n  contents: read\n\n", job)
        for word in ("write\n", "GH_TOKEN", "git push", "gh pr"):
            self.assertNotIn(word, job)


if __name__ == "__main__":
    unittest.main()
