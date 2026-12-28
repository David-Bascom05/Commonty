"""Whoever holds the links tunnel's token can hand strangers a changed page that
reads their links (docs/design/links.md): it lies on one box and no other."""
import re
import unittest
from pathlib import Path

SECRETS = Path(__file__).parents[2] / "fleet" / "secrets"


def holders(files):
    return sorted(name for name, text in files.items() if re.search(r"^links-tunnel-token:", text, re.M))


class LinksToken(unittest.TestCase):
    def test_one_box_at_most_has_it(self):
        files = {p.name: p.read_text() for p in SECRETS.glob("*.yaml")}
        self.assertTrue(files)
        self.assertLessEqual(len(holders(files)), 1, "the token is the fleet owner's own box's alone")

    def test_a_second_one_is_seen(self):
        self.assertEqual(holders({"a": "links-tunnel-token: x\n", "b": "z: 1\nlinks-tunnel-token: y\n", "c": "tunnel-token: x\n"}), ["a", "b"])


if __name__ == "__main__":
    unittest.main()
