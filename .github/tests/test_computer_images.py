# One library of images for computers (docs/design/images.md): the fleet's
# definitions that say `computers` are what the controller takes and what a box
# knows how to build, each by the same check. No second list
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]


def library():
    """The library's images for computers -> the check that builds each"""
    out = {}
    for f in sorted((ROOT / "core/ci/workflow/src/fleet").glob("*.yml")):
        recipe = re.search(r"(?m)^  computers: (\S+)$", f.read_text())
        if recipe:
            out[re.search(r"(?m)^name: (\S+)$", f.read_text())[1]] = recipe[1]
    return out


class ComputerImages(unittest.TestCase):
    def test_the_controller_takes_the_librarys(self):
        text = (ROOT / "core/control/worker/src/compute.rs").read_text()
        table = re.search(r"pub const IMAGES: [^=]*= &\[(.*?)\];", text, re.S)[1]
        self.assertEqual(dict(re.findall(r'\("commonty/([^"]+)", "([^"]+)"\)', table)), {n: n for n in library()})

    def test_a_box_builds_the_librarys(self):
        text = (ROOT / "os/services/compute/images.nix").read_text()
        known = dict(re.findall(r'(?m)^    (\w+) = \{ attribute = "([^"]+)"; disk = \d+; \};', text))
        # a game server's is no computer's image
        self.assertEqual(known.pop("games"), "compute-image-games")
        self.assertEqual(known, library())

    def test_each_is_a_check(self):
        text = (ROOT / "tests/default.nix").read_text()
        for name, check in library().items():
            self.assertRegex(text, rf"(?m)^  {check} = ", name)


if __name__ == "__main__":
    unittest.main()
