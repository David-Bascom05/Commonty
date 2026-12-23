"""Which VM tests a queue run leaves out (.github/vm-plan.py): only those
whose derivation is the very same at main's head and at the change.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
The flake tests need nix; with VM_PLAN_NEEDS_NIX set (vm.yml's list job)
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


class Plan(unittest.TestCase):
    def outputs(self, main, **change):
        def text(drvs, **more):
            return json.dumps({c: {"drv": d, "container": False, "named": True, **more} for c, d in drvs.items()})
        return {"base0": text(main), "shard0": text(change), "shard1": "", "base1": ""}

    def test_dealt_round_the_eval_jobs(self):
        m = load()
        shards = m.split([f"t{i}" for i in range(7)])
        self.assertEqual(len(shards), m.SHARDS)
        self.assertEqual(sorted(sum(shards, [])), [f"t{i}" for i in range(7)])

    def test_only_the_very_same_drv_is_left_out(self):
        out = load().combine(["a", "b", "new"], self.outputs({"a": "da", "b": "db"}, a="da", b="other", new="dn"), "SHA")
        self.assertEqual(out["skipped"], {"a": "SHA"})
        self.assertEqual(out["rest"], [{"check": "b", "drv": "other"}, {"check": "new", "drv": "dn"}])

    def test_an_evaluation_that_failed_runs_everything(self):
        m = load()
        good = self.outputs({"a": "da"}, a="da")["shard0"]
        for bad in (None, "", "Error", "[1]", '{"a": 1}'):
            for side, drv in (("shard0", ""), ("base0", "da")):
                outputs = {"shard0": good, "base0": good}
                if bad is None:
                    del outputs[side]
                else:
                    outputs[side] = bad
                out = m.combine(["a"], outputs, "SHA")
                self.assertEqual((out["rest"], out["skipped"]), ([{"check": "a", "drv": drv}], {}), (side, bad))
        # and with no base commit nothing is left out
        self.assertEqual(m.combine(["a"], self.outputs({"a": "da"}, a="da"), "")["skipped"], {})

    def test_a_box_container_is_left_out_like_any_other(self):
        m = load()
        for drv, named, left_out in (("da", True, True), ("other", True, False), ("da", False, False),
                                     ("da", "true", False)):
            outputs = {"base0": self.outputs({"a": "da"}, a="da")["base0"],
                       "shard0": json.dumps({"a": {"drv": drv, "container": True, "named": named}})}
            out = m.combine(["a"], outputs, "SHA")
            self.assertEqual(out["skipped"], {"a": "SHA"} if left_out else {}, (drv, named))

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

    def test_the_evaluation_gets_no_token(self):
        m = load()
        seen = []

        def run(*args, env=None):
            seen.append((args, env))
            return "{}"

        with mock.patch.object(m, "run", run), mock.patch.dict(os.environ, GH_TOKEN="x", GITHUB_TOKEN="y"):
            m.evaluate([f"t{i}" for i in range(7)], "git+file:///r?shallow=1&rev=1")
        self.assertEqual(len(seen), 3)
        for _, env in seen:
            self.assertNotIn("GH_TOKEN", env)
            self.assertNotIn("GITHUB_TOKEN", env)


# stand-ins for the runner's nix, over two commits: main's head and a change
NIX = """import json, os, re, sys
ref = next(a for a in sys.argv if a.startswith("git+file://") or a.endswith(".drv^*"))
at_main = ref.split("#")[0].endswith("rev=" + os.environ["STUB_MAIN"])
names = ["ci-vm-windows", "kept", "changed", "boxed"] + ([] if at_main else ["new"])
expr = sys.argv[sys.argv.index("--apply") + 1] if "--apply" in sys.argv else ""
if sys.argv[1:3] == ["derivation", "show"]:
    print(json.dumps({"derivations": {"x": {"env": {"buildCommand": "mkdir -p $out\\nexport LOGFILE=/dev/null\\n"
                                                   "/nix/store/driver/bin/nixos-test-driver -o $out\\n"}}}}))
elif "driverInteractive" in expr:
    print(json.dumps(names))
else:
    assert "GH_TOKEN" not in os.environ
    if at_main and os.environ.get("STUB_MAIN_BROKEN"):
        sys.exit("error: main's head does not evaluate")
    assert "builtins.filter (n: cs ? ${n})" in expr
    asked = re.findall(r'"([^"]+)"', expr[expr.rindex(" [ "):])
    print(json.dumps({c: {"drv": f"/nix/store/{c}-now.drv" if c == "changed" and not at_main else f"/nix/store/{c}.drv",
                          "container": c == "boxed", "driver": "/nix/store/driver" if c == "boxed" else ""}
                      for c in asked if c in names}))
"""


def step(job, ident):
    """the shell of one of vm.yml's steps"""
    text = (GITHUB / "workflows" / "vm.yml").read_text()
    text = text[text.index(f"\n  {job}:\n"):]
    text = text[text.index(f"      - id: {ident}\n"):]
    text = text[text.index("        run: |\n") + len("        run: |\n"):]
    lines = []
    for line in text.splitlines():
        if line.strip() and not line.startswith("          "):
            break
        lines.append(line[10:])
    return "\n".join(lines)


class Steps(unittest.TestCase):
    """baseline, list, eval and plan as the runner runs them, one after another"""

    def steps(self, queue="true", dot_github=False, broken=False):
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
            sh("git", "init", "-q", "-b", "main")
            sh("git", "add", "-A")
            sh("git", "commit", "-qm", "main")
            sh("git", "init", "-q", "--bare", origin)
            sh("git", "remote", "add", "origin", origin)
            sh("git", "push", "-q", "origin", "main")
            env["STUB_MAIN"] = sh("git", "rev-parse", "HEAD")
            if broken:
                env["STUB_MAIN_BROKEN"] = "1"
            pathlib.Path(repo, ".github/new" if dot_github else "source").write_text("x")
            sh("git", "add", "-A")
            sh("git", "commit", "-qm", "change")

            def run(job, ident, fails=False, **more):
                temp = tempfile.mkdtemp(dir=d)
                out = os.path.join(temp, "out")
                pathlib.Path(out).touch()
                r = subprocess.run(["bash", "-e", "-c", step(job, ident)], cwd=repo, capture_output=True, text=True,
                                   env={**env, **more, "RUNNER_TEMP": temp, "GITHUB_OUTPUT": out})
                self.assertEqual(r.returncode != 0, fails, r.stderr)
                return dict(line.split("=", 1) for line in pathlib.Path(out).read_text().splitlines())

            base = run("baseline", "baseline", QUEUE=queue)
            names = run("list", "list", BASE=base["base"], TIMES=base["times"])
            outputs = {}
            for i in range(5):
                if names["candidates"] == "[]":
                    break
                shard = dict(SHARD=str(i), CHECKS=names[f"shard{i}"])
                got = run("eval", "base", fails=broken and shard["CHECKS"] != "[]", BASE=base["base"], **shard)
                outputs.update(got)
                # a failed step ends its job: the change is not evaluated
                if not broken:
                    outputs.update(run("eval", "eval", **shard))
            plan = run("plan", "plan", BASE=base["base"], CANDIDATES=names["candidates"],
                       SHARDS=json.dumps(outputs))
            return base["base"], env["STUB_MAIN"], {k: json.loads(v) for k, v in {**names, **plan}.items()}

    def test_a_queue_run_compares_with_mains_head(self):
        base, main, out = self.steps()
        self.assertEqual(base, main)
        self.assertEqual(out["early"], [])
        self.assertEqual(sorted(out["rest"], key=lambda t: t["check"]),
                         [{"check": "changed", "drv": "/nix/store/changed-now.drv"},
                          {"check": "new", "drv": "/nix/store/new.drv"}])
        self.assertEqual(out["skipped"], {"boxed": main, "kept": main})
        self.assertEqual(out["windows"], ["ci-vm-windows"])

    def test_mains_head_that_does_not_evaluate_runs_everything(self):
        _, _, out = self.steps(broken=True)
        self.assertEqual(out["skipped"], {})
        self.assertEqual(sorted(t["check"] for t in out["rest"]), sorted(out["checks"]))

    def test_a_change_to_dot_github_and_any_other_run_leave_nothing_out(self):
        for kw in ({"dot_github": True}, {"queue": "false"}):
            with self.subTest(kw):
                base, _, out = self.steps(**kw)
                self.assertEqual((base, out["rest"], out["skipped"]), ("", [], {}))
                self.assertEqual(out["early"], out["checks"])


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
