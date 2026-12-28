"""The release before is one release everywhere it is named (flake.nix, `released`)"""
import json
import re
import sys
import unittest
import urllib.error
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / ".github/release"))
import released  # noqa: E402

FLAKE, PACKAGE = (ROOT / "flake.nix").read_text(), (ROOT / released.PACKAGE).read_text()


class Released(unittest.TestCase):
    def test_all_three_files_name_one_release(self):
        tag = re.search(r'released\.url = "github:David-Bascom05/Commonty/([^"]+)"', FLAKE)[1]
        self.assertEqual(json.loads((ROOT / "flake.lock").read_text())["nodes"]["released"]["original"]["ref"], tag)
        self.assertIn(f'name = "commonty-storage-released-{tag[1:]}"', PACKAGE)
        self.assertIn(f"/download/{tag}/sha256-", PACKAGE)

    def test_the_command_moves_the_tag_and_the_package_together(self):
        flake, package = released.moved(FLAKE, PACKAGE, "v0.99", "sha256-x.nar.zst", "a" * 64)
        self.assertIn('Commonty/v0.99"', flake)
        self.assertEqual((package.count("0.99"), package.count("a" * 64)), (2, 1))
        self.assertEqual(len(flake.splitlines()), len(FLAKE.splitlines()))

    def test_the_storage_programs_are_found_from_a_box(self):
        name = lambda c, n: f"{c * 32}-{n}"  # noqa: E731
        box, unit, storage, glibc = name("a", "nixos-system"), name("b", "unit"), name("c", released.STORAGE + "-0.1.0"), name("d", "glibc")
        files = {
            "release.json": json.dumps({"boxes": {"one": {"system": f"/nix/store/{box}"}}}),
            "a" * 32 + ".narinfo": f"References: {box} {unit} {glibc}\n",
            "b" * 32 + ".narinfo": f"References: {storage}\n",
            "c" * 32 + ".narinfo": f"URL: s.nar.zst\nFileHash: sha256:{'e' * 64}\n",
        }

        def fetch(url):
            try:
                return files[url.rsplit("/", 1)[1]]
            except KeyError:
                raise urllib.error.HTTPError(url, 404, "", {}, None) from None

        self.assertEqual(released.storage("v0.1", fetch), ("s.nar.zst", "e" * 64))
        del files["c" * 32 + ".narinfo"]
        with self.assertRaises(SystemExit):
            released.storage("v0.1", fetch)
