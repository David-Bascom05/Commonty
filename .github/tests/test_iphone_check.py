"""iphone-check.py: which crates it looks at, for what, and with what in place
of Apple's tools."""
import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

GITHUB = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(GITHUB))
spec = importlib.util.spec_from_file_location("iphone_check", GITHUB / "iphone-check.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


class IphoneCheck(unittest.TestCase):
    def test_every_crate_under_the_app_for_both_a_phone_and_a_simulator(self):
        names = check.built(check.TARGETS[0])
        self.assertTrue({"commonty-app", "commonty-app-device", "commonty-app-keystore", "commonty-network", "commonty-storage"} <= set(names), names)
        self.assertNotIn("commonty-vmm", names)  # a box's alone
        said = check.command(check.TARGETS, names)
        for target in ("aarch64-apple-ios", "aarch64-apple-ios-sim"):
            self.assertIn(target, said)
        self.assertEqual(said[said.index("--bin") + 1], "commonty-app")
        self.assertEqual(said[-2:], ["-D", "warnings"])
        self.assertIn("--keep-going", said)

    def test_the_stand_ins_answer_for_apple_s_tools(self):
        with tempfile.TemporaryDirectory() as d:
            env = check.env_for(check.TARGETS, Path(d), {"PATH": "/usr/bin:/bin"})
            ask = lambda *a: subprocess.run(["xcrun", *a], env=env, check=True, capture_output=True, text=True).stdout.strip()
            self.assertEqual(ask("--sdk", "iphoneos", "--show-sdk-path"), env["SDKROOT"])
            self.assertTrue(Path(env["SDKROOT"]).is_dir())
            self.assertRegex(ask("--show-sdk-version"), r"^\d+\.\d+$")
            for target in ("aarch64_apple_ios", "aarch64_apple_ios_sim"):
                self.assertTrue(Path(env[f"CC_{target}"]).is_file())


if __name__ == "__main__":
    unittest.main()
