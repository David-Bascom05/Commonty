#!/usr/bin/env python3
"""The speech engine's sources are as core/ai/engine/vendor.py wrote them: none changed, added or taken away by hand.
(That they are upstream's is the Nix check `ai`, which makes the folder again.)"""
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest

ENGINE = pathlib.Path(__file__).resolve().parents[2] / "core/ai/engine"


def check(engine):
    return subprocess.run([sys.executable, engine / "vendor.py", "--check"], capture_output=True, text=True)


class Vendor(unittest.TestCase):
    def test_as_the_script_wrote_it(self):
        r = check(ENGINE)
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_a_change_by_hand_is_named(self):
        with tempfile.TemporaryDirectory() as tmp:
            engine = pathlib.Path(tmp, "engine")
            shutil.copytree(ENGINE, engine, ignore=shutil.ignore_patterns("tests", "target"))
            changed, gone, new = "llama.cpp/include/llama.h", "whisper.cpp/LICENSE", "whisper.cpp/src/new.cpp"
            with open(engine / "vendor" / changed, "a") as f:
                f.write("\n")
            (engine / "vendor" / gone).unlink()
            (engine / "vendor" / new).write_text("")
            r = check(engine)
            self.assertNotEqual(r.returncode, 0)
            for f in (changed, gone, new):
                self.assertIn(f, r.stderr)


if __name__ == "__main__":
    unittest.main()
