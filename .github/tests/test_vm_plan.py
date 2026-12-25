"""Which VM tests a queue run leaves out (.github/vm-plan.py):
only those whose derivation is the very same at a commit where they passed.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
The flake tests need nix; with VM_PLAN_NEEDS_NIX set (os.yml's checks)
they fail without it instead of being left out.
"""

import importlib.util
import io
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile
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

    def test_only_the_same_machines_are_left_out(self):
        m = load()

        def evaluated(ref, check):
            if ref == "broken":
                raise subprocess.CalledProcessError(1, "nix")
            return {"test": "", "driver": f"{check} at {ref}" if check == "changed" else check, "parts": ["a", "b"] if check == "first" else []}

        asked = [{"check": "kept", "same": ["old"]}, {"check": "changed", "same": ["old", "older"]}, {"check": "first", "same": []},
                 {"check": "unread", "same": ["broken"]}, {"check": "kept too", "same": ["broken", "old"]}]
        with tempfile.NamedTemporaryFile("r") as out, mock.patch.dict(os.environ, GITHUB_OUTPUT=out.name), \
                mock.patch.object(m, "flake", lambda root=None, sha="new": sha), mock.patch.object(m, "evaluated", evaluated), \
                mock.patch.object(m.subprocess, "run"), mock.patch.object(m, "only_runs_its_driver", lambda *a: True):
            self.assertEqual(list(m.chosen(asked)), ["changed", "first", "unread"])
            self.assertEqual(json.loads(out.read().removeprefix("vm=")), [
                {"check": c, "part": p} for c, p in (("changed", ""), ("first", "a"), ("first", "b"), ("unread", ""))])
            with mock.patch.object(m, "only_runs_its_driver", lambda *a: False), self.assertRaises(SystemExit):
                m.chosen(asked)

    def test_the_full_image_is_built_by_its_own_test_alone(self):
        m = load()
        alone, made, held = "ci-vm-ubuntu-full", [], ["\n"]
        with tempfile.TemporaryDirectory() as d, mock.patch.object(m, "chosen", lambda _: {alone: {"drv": "x"}}), \
                mock.patch.object(m, "make", made.append), mock.patch.object(m, "flake", lambda: "new"), \
                mock.patch.object(m, "sh", lambda *a: held[0]), \
                mock.patch.object(m, "evaluated", lambda *a: {"drv": "x", "driver": "/d", "container": False, "parts": []}), \
                mock.patch.dict(os.environ, RUNNER_TEMP=d), mock.patch.object(m.os, "chdir"), mock.patch.object(m.os, "execvp") as ran:
            m.build(f"{d}/vm", [])
            self.assertEqual((made, os.listdir(f"{d}/vm")), ([], ["tests.json"]))
            m.run(f"{d}/vm", alone)
            held[0] = "github.com=x\n"
            with self.assertRaises(SystemExit):
                m.run(f"{d}/vm", alone)
        ran.assert_called_once()
        self.assertEqual([t["drv"] for t in made[0]], ["x"])
        self.assertIn("/d/bin/nixos-test-driver", ran.call_args.args[1])

    def test_a_test_takes_its_part_whole_or_fails(self):
        m = load()
        made = io.BytesIO()
        with zipfile.ZipFile(made, "w") as z:
            for name, data in (("0.zst", b"shared" * 999), ("1.zst", b"another test's"), ("2.zst", b"own" * 999),
                               ("a.json", b'{"shares": [0, 2]}'), ("b.json", b'{"shares": [0, 1]}')):
                z.writestr(name, data)
        data = made.getvalue()
        about = json.dumps({"workflow_run": {"id": 7}, "size_in_bytes": len(data)}).encode()

        def take(where, part, run="7"):
            with mock.patch.object(m.Artifact, "api", lambda *a: io.BytesIO(about)), mock.patch.object(m.Artifact, "part", part), \
                    mock.patch.dict(os.environ, GITHUB_RUN_ID=run), mock.patch.object(m.time, "sleep"):
                m.fetch(where, "a", "1")

        tries = []

        def ends_early(self, start, end):
            tries.append(start)
            if len(tries) == 2:
                raise ConnectionResetError
            return data[start:end][:5 if len(tries) == 1 else None]

        with tempfile.TemporaryDirectory() as d:
            take(d, ends_early)
            self.assertEqual(sorted(os.listdir(d)), ["0.zst", "2.zst", "a.json"])
            self.assertEqual(pathlib.Path(d, "2.zst").read_bytes(), b"own" * 999)
        spoilt = data.replace(b"ownown", b"ownowm", 1)
        for part, run, error in ((lambda self, start, end: b"", "7", SystemExit),
                                 (lambda self, start, end: data[start:end], "8", SystemExit),
                                 (lambda self, start, end: spoilt[start:end], "7", zipfile.BadZipFile)):
            with tempfile.TemporaryDirectory() as d, self.assertRaises(error):
                take(d, part, run)

    def test_every_path_is_handed_on_once_after_what_it_refers_to(self):
        m = load()
        # b and a's own paths refer to shared ones: those stand first
        got = m.groups({"a": ["shared", "a1", "a2"], "b": ["shared", "b1"], "c": ["shared"]})
        self.assertEqual(got, [(("a", "b", "c"), ["shared"]), (("a",), ["a1", "a2"]), (("b",), ["b1"])])

    def test_a_path_nixpkgs_cache_has_is_not_handed_on(self):
        m = load()
        shown = {"/nix/store/x": {"signatures": ["cache.nixos.org-1:abc"]}, "/nix/store/y": {"signatures": []},
                 "/nix/store/z": {"signatures": ["other-1:cache.nixos.org-1:"]}}
        with mock.patch.object(m, "sh", lambda *a: json.dumps(shown)):
            self.assertEqual(m.closure("x"), {"/nix/store/x": True, "/nix/store/y": False, "/nix/store/z": False})

    def test_its_folder_hides_no_module_of_pythons(self):
        # .github/queue.py beside it
        self.assertEqual((GITHUB / "workflows/vm.yml").read_text().count("python3 -P .github/vm-plan.py"), 3)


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
