"""The iPhone app's folder (app/ios): what the system is told of the app, and
that no account of Apple's is in the repository; and the simulator's driver
(tests/iphone/simulator.py)."""
import importlib.util
import plistlib
import re
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, ROOT / path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


build, simulator = load("iphone_build", "app/ios/build.py"), load("iphone_simulator", "tests/iphone/simulator.py")


class IphoneApp(unittest.TestCase):
    def test_the_system_is_told_what_it_needs(self):
        info = build.info("1.2.3")
        self.assertEqual(info["CFBundleIdentifier"], simulator.APP_ID)
        self.assertEqual(info["MinimumOSVersion"], build.OLDEST)
        self.assertEqual(info["CFBundleShortVersionString"], "1.2.3")
        self.assertIn("UILaunchScreen", info)  # without it the app runs in an old phone's small window
        for name in build.ICONS:
            self.assertTrue(name.startswith(info["CFBundleIcons"]["CFBundlePrimaryIcon"]["CFBundleIconFiles"][0]))

    def test_no_team_and_no_signing_identity_is_in_the_repository(self):
        files = subprocess.run(["git", "ls-files", "-co", "--exclude-standard", "app/ios", "tests/iphone", ".github/workflows/iphone.yml"],
                               cwd=ROOT, check=True, capture_output=True, text=True).stdout.split("\n")
        for f in filter(None, files):
            text = (ROOT / f).read_text(errors="replace")
            self.assertNotRegex(text, r"DEVELOPMENT_TEAM|TeamIdentifier|PROVISIONING_PROFILE|(Apple|iPhone) (Development|Distribution)", f)
            self.assertNotRegex(f, r"\.(mobileprovision|p12|cer|p8|xcodeproj/.*)$")
        self.assertEqual(re.findall(r'"--sign", "([^"]*)"', (ROOT / "app/ios/build.py").read_text()), ["-"])

    def test_both_builds_name_the_same_oldest_ios(self):
        self.assertIn(f'const OLDEST: &str = "{build.OLDEST}";', (ROOT / "app/ios/build.rs").read_text())

    def test_the_simulator_s_app_knows_no_live_address(self):
        text = (ROOT / "app/tauri/src/lib.rs").read_text()
        self.assertRegex(text, r'if cfg!\(all\(target_os = "ios", target_abi = "sim"\)\) \|\| [^\n]*TEST_MODES[^\n]*\{\n\s*commonty_app_device::signin::refuse_pinned\(\);')

    def test_the_newest_ios_there_is_and_a_phone_it_can_be(self):
        phone = lambda name, family="iPhone": {"name": name, "identifier": name, "productFamily": family}
        of = lambda version, phones, platform="iOS", available=True: {"version": version, "platform": platform, "isAvailable": available, "identifier": version, "supportedDeviceTypes": phones}
        listed = {"runtimes": [of("18.6", [phone("iPhone 16")]), of("26.10", [phone("iPad", "iPad"), phone("iPhone 17"), phone("iPhone Air")]), of("26.2", [phone("iPhone 17")]),
                               of("27.0", [phone("iPhone 18")], available=False), of("99.0", [phone("Apple TV")], platform="tvOS")]}
        runtime, one = simulator.newest(listed)
        self.assertEqual((runtime["version"], one["name"]), ("26.10", "iPhone 17"))
        self.assertEqual(simulator.newest({"runtimes": [of("18.6", [phone("iPhone 15"), phone("iPhone 16")])]})[1]["name"], "iPhone 16")
        with self.assertRaises(SystemExit):
            simulator.newest({"runtimes": []})


if __name__ == "__main__":
    unittest.main()
