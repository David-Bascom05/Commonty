#!/usr/bin/env python3
"""Every check in a browser is made with one helper (tests/default.nix,
inBrowser), which gives it its browser and a system font. Without the font a
page's text is there but not drawn, and three checks in one day failed for it.
Run: python3 -m unittest discover -s .github/tests -p 'test_browser_checks.py'"""
import pathlib
import re
import unittest

CHECKS = pathlib.Path(__file__).resolve().parents[2] / "tests/default.nix"


def outside(text):
    """What of the file names a browser or makes a font's settings outside
    the helper and the one font"""
    text = re.sub(r"(?m)^\s*#.*\n", "", text)
    rest = re.sub(r"(?ms)^  (inBrowser|fonts) =\n?.*?;\n(?=  \S)", "", text)
    # a second browser beside the helper's own: in a check the helper makes
    alone = re.sub(r"(?ms)^  \S+ = inBrowser .*?^  '';\n", "", rest)
    return re.findall(r"pkgs\.(?:ungoogled-)?chromium\b|makeFontsConf", rest) + re.findall(r"pkgs\.firefox\b", alone)


class BrowserChecks(unittest.TestCase):
    def test_every_one_is_made_with_the_helper(self):
        text = CHECKS.read_text()
        self.assertEqual(outside(text), [], "make it with inBrowser (tests/default.nix)")
        self.assertGreater(text.count("= inBrowser \""), 5)

    def test_one_of_its_own_is_found(self):
        text = CHECKS.read_text()
        for more in ("${pkgs.chromium}/bin/chromium", "${pkgs.firefox}/bin/firefox", "FONTCONFIG_FILE = pkgs.makeFontsConf { };"):
            self.assertEqual(len(outside(text + f"  mine =\n    {more}\n")), 1, more)

    def test_the_helper_asks_the_browser_for_a_font_first(self):
        text = CHECKS.read_text()
        helper = text[text.index("  inBrowser =\n"):]
        self.assertLess(helper.index("FONTCONFIG_FILE = fonts;"), helper.index('font.mjs "$chromium"'))
        self.assertLess(helper.index('font.mjs "$chromium"'), helper.index("${script}"))


if __name__ == "__main__":
    unittest.main()
