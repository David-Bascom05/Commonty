"""What main keeps for the VM tests' jobs: read back by Nix's own rules, and
nothing nixpkgs' cache has already."""
import importlib.util
import json
import pathlib
import tempfile
import unittest
from unittest import mock

spec = importlib.util.spec_from_file_location("kept", pathlib.Path(__file__).parents[1] / "kept.py")
kept = importlib.util.module_from_spec(spec)
spec.loader.exec_module(kept)


class Kept(unittest.TestCase):
    def test_the_key_says_what_it_holds(self):
        a, b, other = {"out": "/nix/store/a"}, {"out": "/nix/store/b"}, {"out": "/nix/store/c"}
        self.assertEqual(kept.key("maven", [a, b]), kept.key("maven", [b, a]))
        self.assertRegex(kept.key("maven", [a]), "^nix-maven-[0-9a-f]{32}$")
        self.assertNotEqual(kept.key("maven", [a, b]), kept.key("maven", [a, other]))

    def test_only_what_nixpkgs_cache_lacks_is_written(self):
        info = {"narHash": "sha256-x", "narSize": 5, "references": [], "signatures": []}
        got = {"/nix/store/ours": info, "/nix/store/theirs": {**info, "signatures": ["cache.nixos.org-1:abc"]}}
        with tempfile.TemporaryDirectory() as d, mock.patch.object(kept.subprocess, "run"), \
                mock.patch.object(kept, "out_of", lambda *a: json.dumps(got)), mock.patch.object(kept, "write") as wrote:
            kept.make(f"{d}/kept", [{"drv": "x.drv", "out": "/nix/store/ours"}])
        self.assertEqual([c.args[1] for c in wrote.call_args_list], ["/nix/store/ours"])

    def test_the_android_runs_read_what_main_keeps(self):
        flows = pathlib.Path(__file__).parents[1] / "workflows"
        saves = (flows / "kept.yml").read_text()
        self.assertIn("        which: [kept, maven]\n", saves)
        self.assertEqual(saves.count("path: ${{ runner.temp }}/kept\n"), 2)
        for changes in ("app/android.nix", "app/android/deps.json"):
            self.assertIn(f"      - {changes}\n", saves)
        for name in ("check.yml", "android-lost.yml"):
            text = (flows / name).read_text()
            read = text.index("          restore-keys: nix-maven-\n")
            self.assertIn("path: ${{ runner.temp }}/kept\n", text[:read], name)
            self.assertLess(text.index("actions/vm-test" if name == "android-lost.yml" else "install-nix-action"), read, name)
            self.assertLess(read, text.index("nix build"), name)


if __name__ == "__main__":
    unittest.main()
