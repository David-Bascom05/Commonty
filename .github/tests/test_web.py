#!/usr/bin/env python3
# The window's own scripts, tested with node on a stand-in for the page.
#   python3 -B .github/tests/test_web.py
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


class Web(unittest.TestCase):
    def test_the_film_player(self):
        r = subprocess.run(["node", "--test", "tests/movies/player.test.mjs"], cwd=ROOT, capture_output=True, text=True, timeout=60)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_markdown_from_anyone(self):
        r = subprocess.run(["node", "--test", "tests/web/markdown.test.mjs"], cwd=ROOT, capture_output=True, text=True, timeout=60)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_the_screen_a_state_gives_and_the_settings_race(self):
        r = subprocess.run(["node", "--test", "tests/web/app.test.mjs"], cwd=ROOT, capture_output=True, text=True, timeout=60)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)


if __name__ == "__main__":
    unittest.main()
