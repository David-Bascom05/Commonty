#!/usr/bin/env python3
# The window's own scripts, tested with node on a stand-in for the page.
#   python3 -B .github/tests/test_web.py
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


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


if __name__ == "__main__":
    unittest.main()
