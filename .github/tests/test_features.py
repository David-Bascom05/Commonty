"""core/features (.github/features.py): the written crate is the workspace's,
and nothing that ships can reach it."""
import importlib.util
import sys
import tomllib
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("features", ROOT / ".github/features.py")
features = importlib.util.module_from_spec(spec)
with mock.patch.object(sys, "path", list(sys.path)):
    spec.loader.exec_module(features)


class Features(unittest.TestCase):
    def test_it_is_what_the_workspace_gives(self):
        self.assertEqual((ROOT / features.FILE).read_text(), features.made(),
                         "run python3 .github/features.py and commit it (and Cargo.lock)")

    def test_no_crate_depends_on_it(self):
        # features reach a build only where CI selects it by name
        with open(ROOT / "Cargo.toml", "rb") as f:
            members = tomllib.load(f)["workspace"]["members"]
        for member in members:
            self.assertNotIn(features.ME, (ROOT / member / "Cargo.toml").read_text().replace(f'name = "{features.ME}"', ""), member)
        for path in ("release.yml",):
            self.assertNotIn(features.ME, (ROOT / ".github/workflows" / path).read_text(), path)

    def test_every_app_build_selects_it(self):
        text = (ROOT / ".github/workflows/app.yml").read_text()
        for line in text.splitlines():
            if "p=(" in line:
                self.assertIn(f"p=(-p {features.ME})", line)
        self.assertIn(features.ME, (ROOT / ".github/app-build.sh").read_text())

    def test_a_requirement_keeps_to_the_locked_version_s_line(self):
        self.assertEqual([features.compatible(v) for v in ("1.0.230", "0.8.6", "0.0.4", "3.0.0+x")],
                         ["1", "0.8", "0.0.4", "3"])


if __name__ == "__main__":
    unittest.main()
