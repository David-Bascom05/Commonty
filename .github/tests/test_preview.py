"""The app's feature `preview` (app/tauri/src/preview.rs: a made-up account,
unlocked by itself) is in no build but the preview's own."""
import pathlib
import re
import subprocess
import unittest

ROOT = pathlib.Path(__file__).parents[2]
OWN = {"tests/photos/preview/run.nix"}


class Preview(unittest.TestCase):
    def test_no_default_names_it(self):
        t = (ROOT / "app/tauri/Cargo.toml").read_text()
        self.assertIn('\npreview = ["commonty-app-device/testing"]\n', t)
        default = re.search(r"^default = (.*)$", t, re.M)
        self.assertNotIn("preview", default[1] if default else "")

    def test_no_other_build_turns_it_on(self):
        files = subprocess.run(["git", "ls-files", "*.nix", "*.yml", "*.yaml", "*.sh", "*.py", "*.toml", "*.gradle*", "*.kts"], cwd=ROOT, check=True, capture_output=True, text=True).stdout.split()
        self.assertIn(".github/workflows/app.yml", files)
        on = re.compile(r"(features?|Features)\b[^\n]*\bpreview\b|--all-features")
        self.assertTrue(on.search((ROOT / next(iter(OWN))).read_text()), "the pattern finds the one there is")
        for f in files:
            # what Cargo builds of ours, by name; a crate of others' has its own features
            if f in OWN or f == "Cargo.nix" or f.startswith((".github/tests/", "core/ai/engine/vendor/")) or not (ROOT / f).is_file():
                continue
            found = [l for l in (ROOT / f).read_text(errors="replace").splitlines() if on.search(l)]
            self.assertEqual(found, [], f)

    def test_its_models_are_the_apps(self):
        code = "".join((ROOT / f).read_text() for f in ["core/ai/faces/src/models.rs", "core/photos/portrait/src/models.rs", "core/ai/engine/src/sam.rs", "core/looks/src/models.rs"])
        for line in (ROOT / "tests/photos/preview/models.tsv").read_text().splitlines():
            folder, sha, size, where = line.split("\t")
            if folder != "convert":
                for said in (sha, where, f"{int(size):_}"):
                    self.assertIn(f'"{said}"' if said != f"{int(size):_}" else said, code)


if __name__ == "__main__":
    unittest.main()
