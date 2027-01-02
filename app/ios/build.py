#!/usr/bin/env python3
"""The iPhone app for Apple's simulator, as a folder the simulator installs:
cargo's program, Info.plist and the icons, signed by nobody ("ad hoc", which
needs no Apple account). On a Mac with Xcode:
  python3 app/ios/build.py <folder>
The same code for a real iPhone is checked, not packaged: that needs the paid
account's signature. Tests: .github/tests/test_iphone_app.py"""
import json
import os
import plistlib
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
# the oldest iOS the app runs on: cargo, Swift and Info.plist all take it from here
OLDEST = "17.0"
TARGET = "aarch64-apple-ios-sim"
ICONS = {"AppIcon60x60@2x": 120, "AppIcon60x60@3x": 180}


def info(version, oldest=OLDEST):
    """Info.plist with what the build knows"""
    plist = plistlib.loads((HERE / "Info.plist").read_bytes())
    plist |= {
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "MinimumOSVersion": oldest,
        "CFBundleSupportedPlatforms": ["iPhoneSimulator"],
        "CFBundleIcons": {"CFBundlePrimaryIcon": {"CFBundleIconFiles": ["AppIcon60x60"]}},
    }
    return plist


def main(out):
    version = json.loads((ROOT / "app/tauri/tauri.conf.json").read_text())["version"]
    env = os.environ | {"IPHONEOS_DEPLOYMENT_TARGET": OLDEST}
    subprocess.run(["cargo", "build", "--locked", "--target", TARGET, "-p", "commonty-app", "--bin", "commonty-app"], cwd=ROOT, env=env, check=True)
    app = Path(out).resolve() / "Commonty.app"
    shutil.rmtree(app, ignore_errors=True)
    app.mkdir(parents=True)
    shutil.copy2(Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / TARGET / "debug/commonty-app", app)
    (app / "Info.plist").write_bytes(plistlib.dumps(info(version)))
    for name, size in ICONS.items():
        subprocess.run(["sips", "-z", str(size), str(size), ROOT / "app/tauri/icons/icon.png", "--out", app / f"{name}.png"], check=True, stdout=subprocess.DEVNULL)
    subprocess.run(["codesign", "--force", "--sign", "-", app], check=True)
    print(app)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
