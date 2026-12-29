"""What main keeps for os.yml's checks: the outside crates, and nothing
nixpkgs' cache has already."""
import importlib.util
import json
import pathlib
import re
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
spec = importlib.util.spec_from_file_location("nix_crates", pathlib.Path(__file__).parents[1] / "nix-crates.py")
crates = importlib.util.module_from_spec(spec)
spec.loader.exec_module(crates)


class Crates(unittest.TestCase):
    def test_the_crates_are_the_outside_ones_of_every_check_os_yml_builds(self):
        h = "a" * 32
        wanted, ours, other = f"/nix/store/{h}-rust_serde-1.0.1.drv", f"/nix/store/{h}-rust_commonty-storage-0.1.0.drv", f"/nix/store/{h}-crate-serde.drv"
        engine, tests = f"/nix/store/{h}-commonty-ai-engine-native.drv", f"/nix/store/{h}-run-tests-rust_commonty-ai-engine-0.1.0.drv"
        self.assertEqual(crates.outside([ours, wanted, other, engine, tests]), [engine, wanted])
        self.assertTrue({"checks.x86_64-linux.buckets", "checks.x86_64-linux.projects"} <= set(crates.checks()))

    def test_a_job_that_reads_the_crates_gets_what_main_saves(self):
        root = pathlib.Path(__file__).parents[1]
        action, saves = (root / "actions/nix-crates/action.yml").read_text(), (root / "workflows/kept.yml").read_text()
        self.assertIn("    default: crates\n", action)
        self.assertIn("path: ${{ runner.temp }}/${{ inputs.what }}\n", action)
        self.assertEqual(saves.count("path: ${{ runner.temp }}/crates\n"), 2)
        self.assertRegex(crates.key(), "^nix-crates-[0-9a-f]{32}$")
        self.assertIn("restore-keys: nix-${{ inputs.what }}-\n", action)

    def test_main_saves_again_when_what_the_engine_is_made_from_changes(self):
        root = pathlib.Path(__file__).parents[2]
        nix = (root / "core/rust.nix").read_text().split('name = "commonty-ai-engine-native"')[1].split("buildPhase")[0]
        self.assertEqual([f"core/{p}" for p in re.findall(r"^ +\./(ai/engine/\w+)$", nix, re.M)], crates.ENGINE)
        on = (root / ".github/workflows/kept.yml").read_text().split("schedule:")[0]
        for d in crates.ENGINE:
            self.assertIn(f"- {d}/**\n", on)

    def test_only_what_nixpkgs_cache_lacks_is_written(self):
        info = {"narHash": "sha256-x", "narSize": 5, "references": [], "signatures": []}
        got = {"/nix/store/ours": info, "/nix/store/theirs": {**info, "signatures": ["cache.nixos.org-1:abc"]}}
        with tempfile.TemporaryDirectory() as d, mock.patch.object(crates.subprocess, "run"), \
                mock.patch.object(crates.kept, "out_of", lambda *a: json.dumps(got)), mock.patch.object(crates.kept, "write") as wrote:
            crates.make(f"{d}/crates", ["x.drv^*"])
        self.assertEqual([c.args[1] for c in wrote.call_args_list], ["/nix/store/ours"])


if __name__ == "__main__":
    unittest.main()
