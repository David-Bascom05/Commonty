"""app/actions.tsv lists every action a person, a screen or a program can ask
of the app, and whether a test has done it while a sync is held (testing.rs
`during_a_held_sync` holds the `ok` rows to that). This holds the list to the
code: an action with no row, or a row with no action, fails."""
import os
import re
import subprocess
import unittest
from pathlib import Path

APP = Path(__file__).resolve().parents[2] / "app"

# the files that answer each command's `do`, besides its arms in commands.rs
FILES = {
    "photos": ["photos/src/photos.rs", "photos/src/photos_albums.rs", "photos/src/photos_import.rs", "photos/src/photos_backup.rs"],
    "movies": ["movies/src/movies.rs", "movies/src/movies_cast.rs"],
    "pages": ["pages/src/pages.rs"],
    "games": ["games/src/games.rs"],
    "guests": ["games/src/guests.rs"],
    "passwords": ["passwords/src/passwords.rs"],
    "computers": ["computers/src/computers.rs"],
    "apps": ["device/src/apps.rs"],
    "control": ["device/src/control.rs"],
    "crash": ["device/src/crash.rs"],
}
# typed requests: each variant is an action
ENUMS = {"manage": ("core/src/commands.rs", "Manage"), "mail": ("core/src/commands.rs", "Mail"),
         "admin": ("core/src/commands.rs", "Admin"), "git": ("core/src/git.rs", "Git"),
         "org": ("core/src/org.rs", "Org")}
# match arms in those files that are not requests (sizes, kinds, answers)
NOT_ACTIONS = {"g", "g2", "s", "v", "m", "o", "a", "NONE", "webm", "mkv", "m4v", "mov", "mp4", "aarch64", "x86", "x86_64"}
# what a program on this computer asks through the door: the agent protocol's
# requests by their names on the wire, and these, which are not in it
DOOR = ["raise", "terminal.fetch", "terminal.push"]

ARM = re.compile(r'^\s*(?:Some\()?((?:"\w+"(?:\s*\|\s*)?)+)\)?(?:\s+if\s[^=]*)?\s*=>', re.M)
MATCHES = re.compile(r'matches!\([^,]+,\s*((?:"\w+"(?:\s*\|\s*)?)+)\)')


def arms(text):
    text = text.split("#[cfg(test)]\nmod ")[0]
    found = set()
    for pattern in (ARM, MATCHES):
        for m in pattern.finditer(text):
            found.update(re.findall(r'"(\w+)"', m[1]))
    return found - NOT_ACTIONS


def variants(text, name):
    body = re.search(r"pub enum %s \{(.*?)^\}" % name, text, re.M | re.S)[1]
    return {v[0].lower() + v[1:] for v in re.findall(r"^    ([A-Z]\w*)", body, re.M)}


def actions():
    read = lambda f: (APP / f).read_text()
    commands = re.findall(r'"(\w+)"', re.search(r"pub const COMMANDS[^\[]*\[[^\[]*\[(.*?)\];", read("core/src/commands.rs"), re.S)[1])
    handlers = re.split(r"^pub (?:async )?fn (\w+)", read("tauri/src/commands.rs"), flags=re.M)
    handlers = dict(zip(handlers[1::2], handlers[2::2]))
    out = set()
    for c in commands:
        found = arms(handlers.get(c, ""))
        for f in FILES.get(c, []):
            found |= arms(read(f))
        if c in ENUMS:
            found |= variants(read(ENUMS[c][0]), ENUMS[c][1])
        # one that takes no `do` is one action
        out |= {(c, a) for a in found} or {(c, "-")}
    wire = re.findall(r'=> "([a-z]+\.[a-zA-Z]+)",', read("agent/src/proto.rs"))
    return out | {("door", a) for a in DOOR + wire}


def parsed(text):
    return [l.split("\t") for l in text.splitlines() if l and not l.startswith("#")]


def rows():
    return parsed((APP / "actions.tsv").read_text())


def not_run(rows):
    return sum(r[2] == "unproven" for r in rows)


class TheListOfActions(unittest.TestCase):
    def test_every_action_has_one_row(self):
        listed = [(r[0], r[1]) for r in rows()]
        self.assertEqual(len(listed), len(set(listed)), "a row twice")
        self.assertEqual(sorted(actions() - set(listed)), [], "actions with no row")
        self.assertEqual(sorted(set(listed) - actions()), [], "rows with no action")

    def test_every_row_says_what_is_known(self):
        for r in rows():
            self.assertIn(r[2:3], (["ok"], ["unproven"]), r)
            self.assertEqual(len(r), 3 if r[2] == "ok" else 4, f"say why a row is not run, and nothing for one that is: {r}")
            if r[2] == "unproven":
                self.assertTrue(r[3].strip(), r)

    def test_no_more_are_left_not_run_than_on_main(self):
        base = os.environ.get("ACTIONS_BASE") or "origin/main"
        git = lambda *a: subprocess.run(["git", "-C", str(APP.parent), *a], capture_output=True, text=True)
        if git("rev-parse", "--verify", "-q", base + "^{commit}").returncode:
            # a checkout without main: CI's has it
            self.assertFalse(os.environ.get("CI"), f"{base} is not in this checkout, so nothing is compared")
            self.skipTest(f"no {base} here")
        there = git("show", base + ":app/actions.tsv")
        if there.returncode:
            self.skipTest("the list is not on main yet")
        self.assertLessEqual(not_run(rows()), not_run(parsed(there.stdout)), "do the new action while a sync is held (testing.rs, during_a_held_sync)")
