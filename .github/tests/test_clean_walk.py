#!/usr/bin/env python3
"""The packages' test on a clean Ubuntu (app/clean-linux-video.sh) runs only
when the app is packaged, which every release needs. It was red for nine days,
unseen, after the walk began to use xdotool: so every program the window's
code starts is in that container's list, or named here with why the walk does
not need it there.
Run: python3 -B .github/tests/test_clean_walk.py"""
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
WINDOW = ROOT / "app/tauri/src"
# what the walk starts up to the step the container's walk ends at: the
# program, and its package there
NEEDED = {"xdotool": "xdotool"}
# in the bare image
BARE = {"sh", "id", "kill"}
# the walk's too, but after that step or in one left out (WALK_UNTIL, WALK_SKIP)
LATER = {
    "ffmpeg": "the film player's pictures: Movies and Player are left out",
    "ssh-keygen": "Computers, after the videos",
    "&sshd": "Computers, after the videos",
}
# started by no walk
OTHERS = {
    "agenttest.rs": "the test of Developer settings",
    "backups.rs": "a Mac's battery",
    "e2e_every_device_lost.rs": "a test of its own, under cargo",
    "e2e_every_device_lost/phone.rs": "a test of its own, under cargo",
    "e2e_every_device_lost/shared.rs": "a test of its own, under cargo",
    "livecheck.rs": "the check of the live services, by hand",
}


def started(text):
    """What each Command::new is given: the last name in quotes, or the code"""
    out = set()
    for at in re.finditer(r"\bCommand::new\(", text):
        end, depth = at.end(), 1
        while depth:
            depth += {"(": 1, ")": -1}.get(text[end], 0)
            end += 1
        given = text[at.end():end - 1]
        out.add((re.findall(r'"([^"]+)"', given) or [given.strip()])[-1])
    return out


def window():
    return {str(p.relative_to(WINDOW)): started(p.read_text()) for p in sorted(WINDOW.rglob("*.rs"))}


def container():
    script = (ROOT / "app/clean-linux-video.sh").read_text()
    return script, set(re.search(r"^apt-get install -y -qq (xvfb .*?) > /dev/null$", script, re.M)[1].split())


class CleanWalk(unittest.TestCase):
    def test_each_program_is_there_or_said_not_to_be_needed(self):
        known = {*NEEDED, *BARE, *LATER}
        new = {f: sorted(p - known) for f, p in window().items() if f not in OTHERS and p - known}
        self.assertEqual(new, {}, "started by the window's code: put it in NEEDED and in app/clean-linux-video.sh's packages, or say here why the walk there does without it")

    def test_what_it_needs_is_in_the_containers_list(self):
        self.assertEqual(sorted({*NEEDED.values()} - container()[1]), [], "the walk on a clean Ubuntu fails without it: app/clean-linux-video.sh")

    def test_what_is_left_out_is_left_out_still(self):
        self.assertIn("WALK_UNTIL=VideoCannot WALK_SKIP=Movies,Player\n", container()[0], "the walk there is another: read LATER again")

    def test_the_lists_name_what_is_there(self):
        found = window()
        walked = set().union(*(p for f, p in found.items() if f not in OTHERS))
        self.assertEqual(sorted({*NEEDED, *BARE, *LATER} - walked), [], "no longer started")
        self.assertEqual(sorted(f for f in OTHERS if not found.get(f)), [], "starts nothing, or is gone")

    def test_how_a_call_is_read(self):
        self.assertEqual(started('Command::new(var("X").unwrap_or_else(|| "tool".into())); Command::new(&own)'), {"tool", "&own"})


if __name__ == "__main__":
    unittest.main()
