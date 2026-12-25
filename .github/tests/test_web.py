#!/usr/bin/env python3
# The window's own scripts, tested with node on a stand-in for the page.
#   python3 -B .github/tests/test_web.py
import re
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# An error caught and dropped: `catch {}`, `.catch(() => {})`, `, () => null)`
DROPPED = re.compile(r"catch\s*(\(\w*\))?\s*\{\s*\}|(\.catch\(|, )\(\w*\) => (\{\s*\}|null|undefined|\[\])\)")
# How many each file had when this began (2026-12-24). The engine's own errors
# are among the recent ones whoever drops them (app.js, invoke). Lower a
# number when one goes; a new one says why in a comment on its line instead
HAD = {
    "app/web/app.js": 3,
    "app/web/screens/computers/computers.js": 1,
    "app/web/screens/games/games.js": 4,
    "app/web/screens/git/git.js": 15,
    "app/web/screens/home.js": 4,
    "app/web/screens/mail/mail.js": 1,
    "app/web/screens/movies/movies.js": 25,
    "app/web/screens/music/music.js": 15,
    "app/web/screens/pages/pages.js": 3,
    "app/web/screens/pages/take.js": 1,
    "app/web/screens/passwords/passwords.js": 1,
    "app/web/screens/photos/map.js": 1,
    "app/web/screens/photos/photos.js": 7,
    "app/web/screens/photos/video.js": 4,
    "app/web/screens/photos/viewer.js": 1,
    "app/web/screens/projects/projects.js": 1,
    "app/web/screens/projects/reports.js": 2,
    "app/web/screens/settings/apps.js": 3,
    "app/web/screens/settings/movies.js": 1,
    "app/web/screens/settings/music.js": 1,
    "app/web/screens/settings/settings.js": 4,
}


def dropped(text):
    return sum(1 for line in text.split("\n") for _ in DROPPED.finditer(line) if "//" not in re.sub(r"\w://", "", line))


class Web(unittest.TestCase):
    def run_node(self, test):
        r = subprocess.run(["node", "--test", test], cwd=ROOT, capture_output=True, text=True, timeout=60)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_the_kits_parts(self):
        for test in sorted((ROOT / "tests/kit").glob("*.test.mjs")):
            self.run_node(test.relative_to(ROOT).as_posix())

    def test_the_film_player(self):
        self.run_node("tests/movies/player.test.mjs")

    def test_the_example_screen(self):
        self.run_node("tests/web/example_screen.test.mjs")

    def test_markdown_from_anyone(self):
        self.run_node("tests/web/markdown.test.mjs")

    def test_the_screen_a_state_gives_and_the_settings_race(self):
        self.run_node("tests/web/app.test.mjs")

    def test_musics_late_answers(self):
        self.run_node("tests/web/music.test.mjs")

    def test_no_error_is_dropped_without_a_reason(self):
        for bad in ("try { a(); } catch {}", "try { a(); } catch (e) { }", "a().catch(() => {});", "a().catch(() => null);", "a().then(b, () => {});"):
            self.assertEqual(dropped(bad), 1, bad)
        for good in ("a().catch(fail);", "try { a(); } catch { /* no clipboard here */ }", "a().catch(() => {}); // the pointer is gone"):
            self.assertEqual(dropped(good), 0, good)
        more = []
        for top in ("app/web", "app/site"):
            for path in sorted((ROOT / top).rglob("*.js")):
                name = path.relative_to(ROOT).as_posix()
                now, had = dropped(path.read_text()), HAD.get(name, 0)
                if "/vendor/" not in name and now > had:
                    more.append(f"{name}: {now} errors dropped without a word, {had} before: show it, or say why in a comment on its line")
        self.assertEqual(more, [])


if __name__ == "__main__":
    unittest.main()
