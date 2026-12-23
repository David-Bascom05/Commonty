#!/usr/bin/env python3
# .github/macos/minimum.py: the oldest macOS a built Commonty.app says it runs
# on. Run: python3 -B .github/tests/test_macos.py
import os
import plistlib
import struct
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(os.path.dirname(HERE), "macos"))
import minimum  # noqa: E402


def macho(minos=None, old=None):
    """A 64-bit Mach-O header with one load command"""
    cmds = b""
    if minos:
        major, minor = minos
        cmds += struct.pack("<IIIIII", 0x32, 24, 1, (major << 16) | (minor << 8), 0, 0)
    if old:
        major, minor = old
        cmds += struct.pack("<IIII", 0x24, 16, (major << 16) | (minor << 8), 0)
    n = (1 if minos else 0) + (1 if old else 0)
    return struct.pack("<IiiIIIII", 0xFEEDFACF, 0, 0, 2, n, len(cmds), 0, 0) + cmds


def fat(*slices):
    head = struct.pack(">II", 0xCAFEBABE, len(slices))
    off = 8 + 20 * len(slices)
    body = b""
    for s in slices:
        head += struct.pack(">iiIII", 0, 0, off + len(body), len(s), 0)
        body += s
    return head + body


def app(folder, plist, binaries):
    root = os.path.join(folder, "Commonty.app", "Contents")
    os.makedirs(os.path.join(root, "MacOS"))
    with open(os.path.join(root, "Info.plist"), "wb") as f:
        plistlib.dump({"LSMinimumSystemVersion": plist} if plist else {}, f)
    for name, data in binaries.items():
        with open(os.path.join(root, "MacOS", name), "wb") as f:
            f.write(data)
    return os.path.join(folder, "Commonty.app")


class Minimum(unittest.TestCase):
    def test_what_0_12_shipped_passes(self):
        # 0.12's Apple-silicon bundle: Info.plist 10.13, every binary 11.0
        with tempfile.TemporaryDirectory() as d:
            a = app(d, "10.13", {"commonty-app": macho((11, 0)), "commonty-cli": macho((11, 0))})
            got = minimum.said(a)
            self.assertEqual(got, {"Info.plist": "10.13", "commonty-app": "11.0", "commonty-cli": "11.0"})
            self.assertEqual(minimum.wrong(got, "10.13", "11.0"), [])

    def test_a_newer_sdk_raising_a_binary_is_caught(self):
        with tempfile.TemporaryDirectory() as d:
            a = app(d, "10.13", {"commonty-app": macho((26, 0)), "commonty-cli": macho((11, 0))})
            bad = minimum.wrong(minimum.said(a), "10.13", "11.0")
            self.assertEqual(len(bad), 1)
            self.assertIn("commonty-app asks for macOS 26.0", bad[0])

    def test_info_plist_moved_or_missing_is_caught(self):
        with tempfile.TemporaryDirectory() as d:
            a = app(d, "15.0", {"commonty-app": macho((11, 0))})
            self.assertTrue(minimum.wrong(minimum.said(a), "10.13", "11.0"))
        with tempfile.TemporaryDirectory() as d:
            a = app(d, None, {"commonty-app": macho((11, 0))})
            self.assertTrue(minimum.wrong(minimum.said(a), "10.13", "11.0"))

    def test_older_load_commands_and_fat_binaries(self):
        # Intel's 0.12: the app 10.13, its helpers 10.12, in the old command
        with tempfile.TemporaryDirectory() as d:
            a = app(d, "10.13", {"commonty-app": macho(old=(10, 13)), "commonty-cli": macho(old=(10, 12)),
                                 "both": fat(macho((11, 0)), macho(old=(10, 13)))})
            got = minimum.said(a)
            self.assertEqual(got["commonty-cli"], "10.12")
            self.assertEqual(got["both"], "10.13,11.0")
            self.assertEqual(minimum.wrong(got, "10.13", "10.13")[0], "both asks for macOS 10.13,11.0, newer than 10.13")

    def test_a_binary_saying_nothing_is_caught(self):
        with tempfile.TemporaryDirectory() as d:
            a = app(d, "10.13", {"commonty-app": macho()})
            self.assertIn("says no macOS minimum", minimum.wrong(minimum.said(a), "10.13", "11.0")[0])


if __name__ == "__main__":
    unittest.main()
