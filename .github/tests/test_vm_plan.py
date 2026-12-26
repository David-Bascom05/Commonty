"""Which VM tests a queue run leaves out (.github/vm-plan.py):
only those whose derivation is the very same at a commit where they passed.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
The flake tests need nix; with VM_PLAN_NEEDS_NIX set (os.yml's checks)
they fail without it instead of being left out.
"""

import importlib.util
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

GITHUB = pathlib.Path(__file__).resolve().parent.parent


def load():
    spec = importlib.util.spec_from_file_location("vm_plan", GITHUB / "vm-plan.py")
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


DRIVER = "/nix/store/d-driver"
RAN = f"mkdir -p $out\n\n# mute\nexport LOGFILE=/dev/null\n\n{DRIVER}/bin/nixos-test-driver \\\n  -o $out \\\n  \n"


class Plan(unittest.TestCase):
    def test_a_test_that_does_more_than_run_its_driver_is_refused(self):
        m = load()
        for cmd, ok in ((RAN, True), (RAN + "touch $out/more\n", False), ("export X=1\n" + RAN, False),
                        (RAN.replace("-o $out", "-o $out --global-timeout 5"), False), (RAN.replace("d-driver", "e-driver"), False)):
            for shown in ({"derivations": {"x": {"env": {"buildCommand": cmd}}}, "version": 4},
                          {"/nix/store/x.drv": {"env": {"buildCommand": cmd}}}):
                with mock.patch.object(m, "sh", lambda *a: json.dumps(shown)):
                    self.assertIs(m.only_runs_its_driver("/nix/store/x.drv", DRIVER), ok, cmd)

    def make(self, m, check, same, **env):
        """What `make` built and whether the test is to run"""
        def evaluated(ref, check):
            if ref == "broken":
                raise subprocess.CalledProcessError(1, "nix")
            return {"test": "", "drv": "x.drv", "driver": f"{check} at {ref}" if check == "changed" else check, "container": False}

        with tempfile.TemporaryDirectory() as d, mock.patch.dict(os.environ, RUNNER_TEMP=d, GITHUB_OUTPUT=f"{d}/out", **env), \
                mock.patch.object(m, "flake", lambda root=None, sha="new": sha), mock.patch.object(m, "evaluated", evaluated), \
                mock.patch.object(m.subprocess, "run") as ran:
            m.make(check, same)
            made = [c.args[0][-1] for c in ran.call_args_list if c.args[0][:2] == ["nix", "build"]]
            return made, os.path.exists(f"{d}/test.json"), os.path.exists(f"{d}/out") and pathlib.Path(d, "out").read_text()

    def test_only_the_same_machines_are_left_out(self):
        m = load()
        with mock.patch.object(m, "only_runs_its_driver", lambda *a: True):
            for check, same in (("kept", ["old"]), ("kept", ["broken", "old"])):
                self.assertEqual(self.make(m, check, same), ([], False, False), same)
            for check, same in (("changed", ["old", "older"]), ("first", []), ("unread", ["broken"])):
                self.assertEqual(self.make(m, check, same), (["x.drv^*"], True, "run=true\n"), check)
        with mock.patch.object(m, "only_runs_its_driver", lambda *a: False), self.assertRaises(SystemExit):
            self.make(m, "kept", ["old"])

    def test_a_check_with_no_driver_is_built_from_what_it_needs_and_then_run(self):
        m = load()
        shown = {"derivations": {"x.drv": {"inputs": {"drvs": {"a-app.drv": {"outputs": ["out"]}}}}}, "version": 4}
        with tempfile.TemporaryDirectory() as d, mock.patch.dict(os.environ, RUNNER_TEMP=d, GITHUB_OUTPUT=f"{d}/out"), \
                mock.patch.object(m, "flake", lambda: "new"), mock.patch.object(m, "evaluated", lambda *a: {"test": "/nix/store/x.drv", "driver": None}), \
                mock.patch.object(m, "sh", lambda *a: "" if a[1] == "config" else json.dumps(shown)), \
                mock.patch.object(m.subprocess, "run") as built, mock.patch.object(m.os, "execvp") as ran:
            m.make("android-tv-vm", [])
            self.assertEqual([c.args[0][-1] for c in built.call_args_list], ["/nix/store/a-app.drv^out"])
            self.assertEqual(pathlib.Path(d, "out").read_text(), "run=true\n")
            ran.assert_not_called()
            os.environ.pop("GH_TOKEN", None)
            m.run()
            self.assertEqual(ran.call_args.args[1][-1], "/nix/store/x.drv^*")

    def test_a_test_that_would_see_the_token_does_not_run(self):
        m = load()
        with mock.patch.object(m, "sh", lambda *a: "github.com=x\n"), mock.patch.object(m.os, "execvp") as ran, self.assertRaises(SystemExit):
            m.run()
        with mock.patch.dict(os.environ, GH_TOKEN="x"), self.assertRaises(SystemExit):
            m.run()
        ran.assert_not_called()

    def test_its_folder_hides_no_module_of_pythons(self):
        # .github/queue.py beside it
        self.assertEqual((GITHUB / "workflows/vm.yml").read_text().count("python3 -P .github/vm-plan.py"), 2)


# a test whose derivation branches on what differs between two clones
FLAKE = """{
  outputs = { self }: {
    checks.x86_64-linux.t = derivation {
      name = "t"; system = "x86_64-linux"; builder = "/bin/sh";
      count = toString (self.revCount or 0);
      at = toString (self.lastModified or 0);
    };
  };
}
"""


@unittest.skipUnless(shutil.which("nix") or os.environ.get("VM_PLAN_NEEDS_NIX"), "no nix")
class Flake(unittest.TestCase):
    def test_every_clone_of_a_commit_names_the_same_drv(self):
        m = load()
        with tempfile.TemporaryDirectory() as d:
            env = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "GITHUB_"))}
            env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@invalid",
                       GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@invalid",
                       NIX_CONFIG="experimental-features = nix-command flakes")

            def sh(*a, cwd=d):
                return subprocess.run(a, cwd=cwd, env=env, check=True, capture_output=True, text=True).stdout.strip()

            whole, shallow = os.path.join(d, "whole"), os.path.join(d, "shallow")
            sh("git", "init", "-q", "-b", "main", whole)
            pathlib.Path(whole, "flake.nix").write_text(FLAKE)
            sh("git", "add", "-A", cwd=whole)
            for n, at in enumerate(("2026-01-01T00:00:00Z", "2026-01-02T00:00:00Z")):
                env["GIT_COMMITTER_DATE"] = at
                sh("git", "commit", "-q", "--allow-empty", "-m", str(n), cwd=whole)
            sh("git", "clone", "-q", "--depth=1", f"file://{whole}", shallow)
            sha = sh("git", "rev-parse", "HEAD", cwd=whole)

            def drv(ref):
                return sh("nix", "eval", "--raw", "--no-write-lock-file", f"{ref}#checks.x86_64-linux.t.drvPath")

            self.assertEqual(drv(m.flake(whole, sha)), drv(m.flake(shallow, sha)))
            # without the helper's form the whole clone counts its commits
            self.assertNotEqual(drv(f"git+file://{whole}?rev={sha}"), drv(m.flake(whole, sha)))
            # another commit's time is another derivation: it runs
            first = sh("git", "rev-parse", "HEAD~1", cwd=whole)
            self.assertNotEqual(drv(m.flake(whole, first)), drv(m.flake(whole, sha)))


if __name__ == "__main__":
    unittest.main()
