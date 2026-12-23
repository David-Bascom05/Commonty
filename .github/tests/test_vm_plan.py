"""Which VM tests a queue run leaves out (actions/vm-test, .github/vm-plan.py):
only those whose derivation is the very same at main's head and at the change.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
The flake tests need nix; with VM_PLAN_NEEDS_NIX set (os.yml's checks)
they fail without it instead of being left out.
"""

import importlib.util
import json
import os
import pathlib
import re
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


class Plan(unittest.TestCase):
    def test_only_a_derivation_that_just_runs_its_driver_is_named(self):
        m = load()
        ran = "mkdir -p $out\n\n# mute\nexport LOGFILE=/dev/null\n\n/nix/store/d/bin/nixos-test-driver \\\n  -o $out \\\n  \n"
        for cmd, ok in ((ran, True), (ran + "touch $out/more\n", False), ("export X=1\n" + ran, False),
                        (ran.replace("-o $out", "-o $out --global-timeout 5"), False),
                        (ran.replace("/nix/store/d/", "/nix/store/e/"), False)):
            for shown in ({"derivations": {"x": {"env": {"buildCommand": cmd}}}, "version": 4},
                          {"/nix/store/x.drv": {"env": {"buildCommand": cmd}}}):
                with mock.patch.object(m, "run", lambda *a, env=None: json.dumps(shown)):
                    self.assertIs(m.named("/nix/store/x.drv", "/nix/store/d"), ok, cmd)

    def test_the_evaluation_of_mains_head_gets_no_token(self):
        m = load()
        seen = []

        def run(*args, env=None):
            seen.append((args, env))
            return "/nix/store/x.drv\n"

        with mock.patch.object(m, "run", run), mock.patch.object(m, "flake", lambda sha=None: f"git+file:///r?rev={sha}"), \
                mock.patch.dict(os.environ, GH_TOKEN="x", GITHUB_TOKEN="y"):
            self.assertEqual(m.drv('a"b', "SHA"), "/nix/store/x.drv")
        (args, env), = seen
        self.assertIn("git+file:///r?rev=SHA#checks.x86_64-linux", args)
        self.assertIn('cs ? ${"a\\"b"}', args[-1])
        self.assertNotIn("GH_TOKEN", env)
        self.assertNotIn("GITHUB_TOKEN", env)


# stand-ins for the runner's nix, over two commits: main's head and a change
NIX = """import json, os, re, sys
ref = next(a for a in sys.argv if a.startswith("git+file://") or a.endswith(".drv^*"))
if sys.argv[1:3] == ["derivation", "show"]:
    extra = "touch $out/more\\n" if os.environ.get("STUB_MORE") else ""
    print(json.dumps({"derivations": {"x": {"env": {"buildCommand": "mkdir -p $out\\nexport LOGFILE=/dev/null\\n"
                                                   "/nix/store/driver/bin/nixos-test-driver -o $out\\n" + extra}}}}))
    sys.exit()
assert "GH_TOKEN" not in os.environ
at_main = ref.split("#")[0].endswith("rev=" + os.environ["STUB_MAIN"])
if "--raw" in sys.argv:
    assert at_main, ref
    check = re.search(r'cs \\? \\$\\{"([^"]+)"\\}', sys.argv[-1]).group(1)
else:
    check = ref.rsplit(".", 1)[1]
if at_main and os.environ.get("STUB_MAIN_BROKEN"):
    sys.exit("error: main's head does not evaluate")
drv = f"/nix/store/{check}-now.drv" if check == "changed" and not at_main else f"/nix/store/{check}.drv"
if "--raw" in sys.argv:
    print("" if at_main and check == "new" else drv, end="")
else:
    box = check.startswith("boxed")
    print(json.dumps({"drv": drv, "container": box, "driver": "/nix/store/driver" if box else ""}))
"""


def step(path, ident):
    """the shell of the step with that id, of a workflow or an action"""
    text = (GITHUB / path).read_text()
    text = text[text.index(f"- id: {ident}\n"):]
    head, text = text.split("run: |\n", 1)
    indent = len(head.rsplit("\n", 1)[1]) + 2
    lines = []
    for line in text.splitlines():
        if line.strip() and not line.startswith(" " * indent):
            break
        lines.append(line[indent:])
    return "\n".join(lines)


class Steps(unittest.TestCase):
    """vm.yml's list step, then each test's own step of actions/vm-test, as
    the runner runs them"""

    def steps(self, checks, queue="true", dot_github=False, broken=False, more=False):
        """(base, main's head, {check: the step's outputs, or None when it failed})"""
        with tempfile.TemporaryDirectory() as d:
            repo, origin = os.path.join(d, "repo"), os.path.join(d, "origin.git")
            env = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "GITHUB_", "GH_"))}
            env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@invalid",
                       GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@invalid", PYTHONDONTWRITEBYTECODE="1",
                       PATH=f"{d}/bin{os.pathsep}{env['PATH']}")

            def sh(*a):
                return subprocess.run(a, cwd=repo, env=env, check=True, capture_output=True, text=True).stdout.strip()

            os.mkdir(os.path.join(d, "bin"))
            p = pathlib.Path(d, "bin", "nix")
            p.write_text(f"#!{sys.executable}\n{NIX}")
            p.chmod(0o755)
            shutil.copytree(GITHUB, os.path.join(repo, ".github"), ignore=shutil.ignore_patterns("__pycache__"))
            os.mkdir(os.path.join(repo, "tests"))
            shutil.copy(GITHUB.parent / "tests/default.nix", os.path.join(repo, "tests"))
            sh("git", "init", "-q", "-b", "main")
            sh("git", "add", "-A")
            sh("git", "commit", "-qm", "main")
            sh("git", "init", "-q", "--bare", origin)
            sh("git", "remote", "add", "origin", origin)
            sh("git", "push", "-q", "origin", "main")
            env["STUB_MAIN"] = sh("git", "rev-parse", "HEAD")
            if broken:
                env["STUB_MAIN_BROKEN"] = "1"
            if more:
                env["STUB_MORE"] = "1"
            pathlib.Path(repo, ".github/new" if dot_github else "source").write_text("x")
            sh("git", "add", "-A")
            sh("git", "commit", "-qm", "change")

            def run(script, **vars):
                temp = tempfile.mkdtemp(dir=d)
                out = os.path.join(temp, "out")
                pathlib.Path(out).touch()
                r = subprocess.run(["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c", script], cwd=repo,
                                   capture_output=True, text=True,
                                   env={**env, **vars, "RUNNER_TEMP": temp, "GITHUB_OUTPUT": out})
                if r.returncode:
                    return None
                return dict(line.split("=", 1) for line in pathlib.Path(out).read_text().splitlines())

            listed = run(step("workflows/vm.yml", "list"), QUEUE=queue)
            self.assertIn("ci-vm", json.loads(listed["checks"]))
            base = listed["base"]
            test = step("actions/vm-test/action.yml", "kind")
            return base, env["STUB_MAIN"], {c: run(test, CHECK=c, BASE=base) for c in checks}

    def same(self, out):
        return {c: o and o["same"] for c, o in out.items()}

    def test_only_the_very_same_drv_is_left_out(self):
        base, main, out = self.steps(["kept", "boxed", "changed", "new"])
        self.assertEqual(base, main)
        self.assertEqual(self.same(out), {"kept": "true", "boxed": "true", "changed": "false", "new": "false"})
        self.assertEqual(out["boxed"]["container"], "true")

    def test_mains_head_that_does_not_evaluate_runs_the_test(self):
        _, _, out = self.steps(["kept"], broken=True)
        self.assertEqual(self.same(out), {"kept": "false"})

    def test_a_box_container_that_does_more_than_run_its_driver_is_never_left_out(self):
        _, _, out = self.steps(["boxed"], more=True)
        self.assertEqual(out, {"boxed": None})

    def test_a_change_to_dot_github_and_any_other_run_leave_nothing_out(self):
        for kw in ({"dot_github": True}, {"queue": "false"}):
            with self.subTest(kw):
                base, _, out = self.steps(["kept"], **kw)
                self.assertEqual((base, self.same(out)), ("", {"kept": "false"}))

    def test_only_what_is_the_same_as_main_is_not_built(self):
        action = (GITHUB / "actions/vm-test/action.yml").read_text()
        after = action[action.index("    - name: The host of a box container"):]
        for block in re.split(r"(?m)^    - ", after):
            if "nix build" in block or "nixos-test-driver" in block or "modprobe" in block:
                self.assertIn("steps.kind.outputs.same != 'true'", block)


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
