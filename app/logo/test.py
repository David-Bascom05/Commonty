#!/usr/bin/env python3
"""The icons' tests (the flake check `logo`): what is committed is what
generate.py makes, everything that shows an icon takes one of those, and
scan.py catches what it should. Needs generate.py's tools."""

import json
import math
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import generate
import scan

ROOT = scan.ROOT
MADE = generate.outputs()


def read(path):
    return (ROOT / path).read_text()


class Committed(unittest.TestCase):
    def test_every_output_is_what_the_script_makes(self):
        differ = [p for p, data in MADE.items() if not (ROOT / p).is_file() or (ROOT / p).read_bytes() != data]
        self.assertEqual(differ, [], "run app/logo/make.sh and commit what it writes")
        self.assertEqual(read("app/logo/outputs.txt").split(), list(MADE), "run app/logo/make.sh")

    def test_no_other_icon_and_no_default_one(self):
        self.assertEqual(scan.scan_repository(), [])


class Taken(unittest.TestCase):
    """every place that shows an icon takes a made one"""

    def test_android(self):
        res = "app/android/app/src/main/res"
        manifest = read("app/android/app/src/main/AndroidManifest.xml")
        self.assertIn('android:icon="@mipmap/ic_launcher"', manifest)
        self.assertIn('android:roundIcon="@mipmap/ic_launcher_round"', manifest)
        for f in (ROOT / "app/android/app/src/main/java").rglob("*.kt"):
            text = f.read_text()
            for icon in re.findall(r"setSmallIcon\(([^)]*)\)", text):
                self.assertEqual(icon, "R.drawable.ic_stat_logo", f.name)
        for name in ("ic_launcher", "ic_launcher_round"):
            xml = MADE[f"{res}/mipmap-anydpi-v26/{name}.xml"].decode()
            for layer in ("background", "foreground", "monochrome"):
                self.assertIn(f"<{layer} ", xml)

    def test_the_adaptive_icons_shapes_stay_in_the_safe_zone(self):
        # every mask keeps the middle circle, 66 of the layer's 108dp
        logo = generate.Logo()
        scale = generate.SHOWN / logo.side
        middle = logo.x + logo.side / 2
        cap, r = logo.stroke / 2, logo.r
        points = [(11, 23, cap), (25, 23, cap), (18, 14, cap), (float(logo.cx), float(logo.cy), r)]
        self.assertEqual(logo.arc, "M11 23c0-5 3-9 7-9s7 4 7 9", "the points above are the arc's")
        for x, y, reach in points:
            self.assertLess((math.hypot(x - middle, y - middle) + reach) * scale, 33, (x, y))

    def test_linux(self):
        conf = json.loads(read("app/tauri/tauri.conf.json"))["bundle"]
        linux = [p for p in MADE if p.startswith("app/tauri/icons/linux/hicolor/")]
        wanted = {p.replace("app/tauri/icons/linux", "/usr/share/icons"): p.removeprefix("app/tauri/") for p in linux}
        for kind in ("deb", "rpm", "appimage"):
            files = conf["linux"][kind]["files"]
            self.assertEqual({k: v for k, v in files.items() if k.startswith("/usr/share/icons/")}, wanted, kind)
        # AppImages are made with the deb's entry
        for kind in ("deb", "rpm"):
            self.assertEqual(conf["linux"][kind]["desktopTemplate"], "linux.desktop")
        self.assertIn(f"\nIcon={generate.APP_ID}\n", read("app/tauri/linux.desktop"))
        self.assertIn(f'icon = "{generate.APP_ID}";', read("app/package.nix"))

    def test_the_desktop_knows_the_installed_app_by_its_name(self):
        """a portal takes the name Dictation gives it only where a desktop file of that name is installed; the packages' own is Commonty.desktop"""
        self.assertIn(f'pub const APP_ID: &str = "{generate.APP_ID}";', read("app/dictation/src/wayland.rs"))
        linux = json.loads(read("app/tauri/tauri.conf.json"))["bundle"]["linux"]
        for kind in ("deb", "rpm"):
            self.assertEqual(linux[kind]["files"].get(f"/usr/share/applications/{generate.APP_ID}.desktop"), "known.desktop", kind)
        known = read("app/tauri/known.desktop").splitlines()
        # no second entry in the menu
        for line in ("[Desktop Entry]", "Type=Application", "Name=Commonty", "Exec=commonty-app", f"Icon={generate.APP_ID}", "NoDisplay=true"):
            self.assertIn(line, known)
        self.assertIn(f'name = "{generate.APP_ID}";', read("app/package.nix"))

    def test_the_bundles_name_made_files(self):
        conf = json.loads(read("app/tauri/tauri.conf.json"))["bundle"]
        nsis, wix = conf["windows"]["nsis"], conf["windows"]["wix"]
        named = conf["icon"] + [nsis["installerIcon"], nsis["headerImage"], nsis["sidebarImage"], wix["bannerPath"], wix["dialogImagePath"]]
        for f in named:
            self.assertIn(f"app/tauri/{f}", MADE, f)


class Scan(unittest.TestCase):
    """the scan fails on what it is there for"""

    def test_an_icon_nobody_made(self):
        files = [
            "app/tauri/icons/extra.png",
            "app/android/app/src/main/res/drawable-v24/ic_launcher_foreground.xml",
            "workers/site/static/favicon.ico",
            "app/web/kit/icons/mail.svg",
            "app/android/app/src/main/res/values/strings.xml",
        ]
        self.assertEqual(scan.strays(files, set(MADE)), sorted(files[:3]))

    def test_a_picture_packed_again_is_the_same_picture(self):
        png = MADE["app/tauri/icons/128x128.png"]
        magick = shutil.which("magick") or shutil.which("convert")
        for options in (["-define", "png:compression-filter=0"], ["-define", "png:compression-filter=4"]):
            other = subprocess.run(
                [magick, "png:-", *options, "-strip", "PNG32:-"], input=png, stdout=subprocess.PIPE, check=True
            ).stdout
            self.assertNotEqual(other, png)
            self.assertEqual(scan.pixels(other), scan.pixels(png))
        self.assertNotEqual(scan.pixels(png), scan.pixels(MADE["app/tauri/icons/32x32.png"]))

    def test_a_default_icon_in_a_build(self):
        # a picture stands in for Tauri's, which the repository does not hold
        png = MADE["app/tauri/icons/32x32.png"]
        known = {scan.pixels(png)}
        with tempfile.TemporaryDirectory() as d:
            apk = Path(d, "app.apk")
            with zipfile.ZipFile(apk, "w", zipfile.ZIP_DEFLATED) as z:
                z.writestr("res/aB.png", png)
            self.assertEqual(scan.default_icons("apk", apk.read_bytes(), known), ["apk!res/aB.png"])
        self.assertEqual(scan.default_icons("ico", MADE["app/tauri/icons/icon.ico"], known), ["ico"])
        self.assertTrue(scan.defaults())
        self.assertEqual(scan.scan_built([ROOT / "app/tauri/icons"]), [])


if __name__ == "__main__":
    unittest.main()
