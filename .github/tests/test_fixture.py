"""tests/fixture.sh, against a stand-in nix."""

import os
import pathlib
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent.parent
BOX = "/nix/store/" + "a" * 32 + "-vm-test-run-enrolled.drv"
OUT = "/nix/store/" + "b" * 32 + "-vm-test-run-enrolled"


class Fixture(unittest.TestCase):
    def run_script(self, closure, *args):
        with tempfile.TemporaryDirectory() as d:
            fake = {
                "nix": f'echo "$@" >> {d}/calls\n'
                       'case $1 in eval) echo /nix/store/check.drv ;;\n'
                       'copy) out=${3#file://}; mkdir -p "${out%\\?*}/nar" ;; esac\n',
                "nix-store": f'case $1$2 in -qR*) printf "%s\\n" {closure} ;; -q--outputs) echo {OUT} ;; esac\n',
            }
            for name, body in fake.items():
                path = pathlib.Path(d, name)
                path.write_text("#!/usr/bin/env bash\n" + body)
                path.chmod(0o755)
            r = subprocess.run(["bash", str(ROOT / "tests/fixture.sh"), *args], capture_output=True, text=True,
                               cwd=d, env={**os.environ, "PATH": f"{d}{os.pathsep}{os.environ['PATH']}"})
            calls = pathlib.Path(d, "calls")
            return r, calls.read_text() if calls.exists() else ""

    def test_the_name_is_the_box_s_own_store_path(self):
        other = "/nix/store/" + "c" * 32 + "-vm-test-run-unlock.drv"
        r, _ = self.run_script(f"{other} {BOX}", "name", ".#checks.x86_64-linux.unlock")
        self.assertEqual(r.stdout.strip(), "fixture-" + "b" * 32, r.stderr)

    def test_a_check_with_no_box_gives_no_name(self):
        r, _ = self.run_script("/nix/store/" + "c" * 32 + "-vm-test-run-boot.drv", "name", ".#x")
        self.assertNotEqual(r.returncode, 0)
        self.assertEqual(r.stdout, "")

    def test_the_box_is_copied_out(self):
        r, calls = self.run_script(BOX, "give", ".#x", "cache")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn(f"copy --to file://cache?compression=zstd {OUT}", calls)


if __name__ == "__main__":
    unittest.main()
