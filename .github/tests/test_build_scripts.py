"""The app's build scripts find their crate where cargo runs them.

A target directory shared by several checkouts of the repository (the
laptop's worktrees) runs a build script built in one checkout for another;
a script that took its directory from env!("CARGO_MANIFEST_DIR") read the
first checkout's files, or failed once that checkout was gone.
"""
import glob
import os
import shutil
import subprocess
import tempfile
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


class BuildScripts(unittest.TestCase):
    def test_no_script_takes_its_directory_from_when_it_was_built(self):
        for path in sorted(glob.glob(os.path.join(ROOT, "app", "*", "build.rs"))):
            with open(path) as f:
                self.assertNotIn('env!("CARGO_MANIFEST_DIR")', f.read(), path)

    @unittest.skipUnless(shutil.which("rustc"), "no rustc here")
    def test_a_script_built_in_one_checkout_reads_the_other(self):
        script = os.path.join(ROOT, "app", "device", "build.rs")
        with tempfile.TemporaryDirectory() as tmp:
            def checkout(name, version):
                for crate in ("device", "tauri"):
                    os.makedirs(os.path.join(tmp, name, "app", crate))
                with open(os.path.join(tmp, name, "app", "tauri", "Cargo.toml"), "w") as f:
                    f.write(f'[package]\nname = "commonty-app"\nversion = "{version}"\n')
                return os.path.join(tmp, name, "app", "device")
            built_in, run_in = checkout("one", "1.0.0"), checkout("two", "2.0.0")
            binary = os.path.join(tmp, "build-script")
            subprocess.run(["rustc", "--edition", "2021", "-o", binary, script], check=True,
                           env=dict(os.environ, CARGO_MANIFEST_DIR=built_in), capture_output=True)
            # the checkout it was built in is gone, as a removed worktree is
            shutil.rmtree(os.path.join(tmp, "one"))
            out = subprocess.run([binary], env=dict(os.environ, CARGO_MANIFEST_DIR=run_in, CARGO_CFG_TARGET_OS="linux"),
                                 capture_output=True, text=True)
            self.assertEqual(out.returncode, 0, out.stderr)
            self.assertIn("cargo:rustc-env=COMMONTY_APP_VERSION=2.0.0", out.stdout)


if __name__ == "__main__":
    unittest.main()
