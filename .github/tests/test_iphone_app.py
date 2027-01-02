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

    def test_a_build_for_an_iphone_has_no_weaker_key(self):
        swift = (ROOT / "app/ios/Sources/Enclave.swift").read_text()
        whole = re.fullmatch(r"(.*)#if targetEnvironment\(simulator\)\n(.*)#else\n(.*)#endif\n(.*)", swift, re.S)
        self.assertTrue(whole, "one choice, made when it is compiled")
        before, simulated, phone, after = whole.groups()
        self.assertIn("P256.KeyAgreement.PrivateKey()", simulated)
        for part in (before, phone, after):
            self.assertNotRegex(part, r"(?<!SecureEnclave\.)P256\.KeyAgreement\.PrivateKey|rawRepresentation: blob")
        for rule in ("SecureEnclave.P256.KeyAgreement.PrivateKey(accessControl: rules)", "kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly",
                     ".userPresence", "SecureEnclave.isAvailable"):
            self.assertIn(rule, phone)
        # and no file under a PIN in the Enclave's place
        store = (ROOT / "app/keystore/src/lib.rs").read_text()
        self.assertIn('#[cfg(not(target_os = "ios"))]\n        "file" =>', store)
        self.assertRegex(store, r'target_os = "ios"\) \{\n    &\["enclave"\]\n')

    def test_the_key_that_needs_nobody_is_photos_alone(self):
        """docs/design/add-key.md, On an iPhone"""
        swift = (ROOT / "app/ios/Sources/Enclave.swift").read_text()
        phone = swift[swift.index("#else"):]
        own, sending = phone[:phone.index("static func makeForSending")], phone[phone.index("static func makeForSending"):]
        self.assertNotIn("AfterFirstUnlock", own)
        self.assertIn("kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly, [.privateKeyUsage]", sending)
        self.assertNotIn("rawRepresentation: blob", phone)
        # one door to it, which the device's own store does not go through
        asks = [f.relative_to(ROOT).as_posix() for f in (ROOT / "app").rglob("*.rs") if re.search(r'"sending\.', f.read_text())]
        self.assertEqual(asks, ["app/keystore/src/enclave.rs"])
        self.assertNotIn("sending", (ROOT / "app/keystore/src/lib.rs").read_text().lower())
        uses = [f.relative_to(ROOT).as_posix() for f in (ROOT / "app").rglob("*.rs") if "commonty_app_keystore::for_photos" in f.read_text()]
        self.assertEqual(uses, ["app/photos/src/photos_iphone.rs"])

    def test_a_run_while_locked_is_given_no_way_to_the_device(self):
        text = (ROOT / "app/photos/src/photos_iphone.rs").read_text()
        runs = text[text.index("    pub fn jobs("):text.index("    pub struct ThisPhone")]
        self.assertNotRegex(runs, r"\bDevice\b|unlocked\(")
        self.assertIn("now() as i64 - HOUR, &ios::job_goes", runs, "no photo of the last hour")
        # iOS is told of it before the app starts, by the name Info.plist has; a simulator alone can say it began
        plist = build.info("1.0")
        self.assertEqual(plist["UIBackgroundModes"], ["processing"])
        job = (ROOT / "app/ios/Sources/Job.swift").read_text()
        self.assertEqual([re.search(r'name = "([^"]+)"', job)[1]], plist["BGTaskSchedulerPermittedIdentifiers"])
        self.assertRegex(job, r"(?s)#if targetEnvironment\(simulator\)\n[^#]*static func begin\(\)[^#]*#endif")
        self.assertRegex((ROOT / "app/device/src/ios.rs").read_text(), r'#\[cfg\(target_abi = "sim"\)\]\npub fn job_begin')
        setup = (ROOT / "app/tauri/src/lib.rs").read_text()
        self.assertLess(setup.index("ios::job_ready()"), setup.index("    builder\n"))

    def test_nothing_is_kept_in_a_keychain(self):
        # a keychain's items can go to iCloud's: the key's files stay in a folder no backup takes
        for f in [*(ROOT / "app/ios").rglob("*.swift"), *(ROOT / "app/ios").rglob("*.rs"), ROOT / "app/keystore/src/enclave.rs"]:
            self.assertNotRegex(f.read_text(), r"SecItem|kSecAttrSynchronizable|NSUbiquitous", f.name)
        setup = (ROOT / "app/tauri/src/lib.rs").read_text()
        self.assertLess(setup.index("ios::no_backup(&dir)?"), setup.index("Device::open(&dir)"), "before anything is kept")
        # a folder outside the app's own is never touched: a simulator's path has the Mac's own Library in it
        keeps = (ROOT / "app/ios/Sources/Phone.swift").read_text()
        keeps = keeps[keeps.index("func noBackup"):]
        self.assertLess(keeps.index("hasPrefix(home) else { throw"), keeps.index("createDirectory"))

    def test_the_time_off_the_screen_goes_back_to_ios_only_once_the_app_is_locked(self):
        """Given back before, iOS stops the app with its keys in memory"""
        phone = (ROOT / "app/ios/Sources/Phone.swift").read_text()
        self.assertIn('beginBackgroundTask(withName: "lock") { keep { spent = true } }', phone)
        self.assertIn("(resting != .invalid && !spent)", phone)
        loop = (ROOT / "app/tauri/src/lib.rs").read_text()
        self.assertEqual(loop.count("ios::rest()"), 1)
# right after the lock, with no wait between: iOS runs an app off the screen slowly, and ends one that is late
        self.assertRegex(loop, r"leaving::lock\(&handle, why\);\n[^\n]*\n\s+\}\n\s+\}\n(\s+//[^\n]*\n)*\s+if !device\.is_unlocked\(\) \{\n\s+off = Default::default\(\);\n\s+if !commonty_app_device::ios::in_front\(\) \{\n\s+commonty_app_device::ios::rest\(\);")

    def test_a_test_s_servers_are_named_to_a_simulator_alone(self):
        text = (ROOT / "app/device/src/ios.rs").read_text()
        self.assertEqual(text.count("COMMONTY_TEST_FLEET"), 1)
        self.assertRegex(text, r'#\[cfg\(target_abi = "sim"\)\]\npub fn test_fleet\(\) -> Option<String> \{\n    let text = std::env::var\("COMMONTY_TEST_FLEET"\)')
        self.assertRegex(text, r'#\[cfg\(not\(target_abi = "sim"\)\)\]\npub fn test_fleet\(\) -> Option<String> \{\n    None\n')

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
