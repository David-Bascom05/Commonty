"""Which VM tests a queue run leaves out (.github/vm-plan.py): only what
main's last nightly run passed as the very same derivation.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
The flake tests need nix; with VM_PLAN_NEEDS_NIX set (vm.yml's list job)
they fail without it instead of being left out.
"""

import copy
import importlib.util
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest
from datetime import datetime, timezone
from unittest import mock

GITHUB = pathlib.Path(__file__).resolve().parent.parent


def load():
    spec = importlib.util.spec_from_file_location("vm_plan", GITHUB / "vm-plan.py")
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    # the same with and without GitHub Actions' variables
    m.REPO, m.SERVER = "o/r", "https://github.com"
    return m


NOW = datetime(2026, 12, 23, 12, 0, tzinfo=timezone.utc)
HEAD = "a" * 40
MAIN = {HEAD, "b" * 40}
RUN = {"id": 7, "run_attempt": 1, "event": "schedule", "head_branch": "main", "status": "completed",
       "conclusion": "failure", "path": ".github/workflows/vm.yml", "head_sha": HEAD,
       "created_at": "2026-12-23T00:23:00Z", "html_url": "https://github.com/o/r/actions/runs/7",
       "repository": {"id": 1}, "head_repository": {"id": 1}}
CERT = {"buildTrigger": "schedule", "sourceRepositoryRef": "refs/heads/main",
        "buildSignerURI": "https://github.com/o/r/.github/workflows/vm.yml@refs/heads/main",
        "sourceRepositoryDigest": HEAD, "runInvocationURI": "https://github.com/o/r/actions/runs/7/attempts/1"}
HOSTS = {"boxed": {"image": "ubuntu24 1", "kernel": "6.8", "zfs": "2.2"}}
LISTED = {"tests": {c: {"drv": f"/nix/store/{c}.drv", "container": c == "boxed", "named": True}
                    for c in ("a", "b", "boxed")}, "hosts": HOSTS}


def job(name, conclusion="success", **more):
    return {"name": f"vm ({name})", "conclusion": conclusion, "run_id": 7, "head_sha": HEAD, **more}


class Baseline(unittest.TestCase):
    def baseline(self, runs=None, certs=None, jobs=None, listed=LISTED, fail=None):
        m = load()
        runs = [RUN] if runs is None else runs
        certs = [CERT] if certs is None else certs
        jobs = [job("a"), job("b"), job("boxed")] if jobs is None else jobs
        self.calls = []

        def run(*args, env=None):
            self.calls.append(args)
            if fail and fail in args:
                raise m.Refused(f"{fail} failed")
            if args[:3] == ("gh", "run", "download"):
                into = args[args.index("--dir") + 1]
                pathlib.Path(into, "vm-baseline.json").write_text(json.dumps(listed))
                return ""
            if args[:3] == ("gh", "attestation", "verify"):
                return json.dumps([{"verificationResult": {"signature": {"certificate": c}}} for c in certs])
            path = args[2]
            if "/workflows/vm.yml/runs?" in path:
                self.assertIn("&branch=main&status=completed", path)
                event = path.split("event=")[1].split("&")[0]
                return json.dumps({"workflow_runs": [r for r in runs if r["event"] == event]})
            self.assertIn("/attempts/1/jobs?", path)
            return json.dumps({"jobs": jobs})

        with mock.patch.object(m, "run", run), mock.patch.object(m, "landed", lambda: MAIN):
            return m.baseline(NOW)

    def none(self, **kw):
        self.assertEqual(self.baseline(**kw), {"run": "", "tests": {}, "hosts": {}})

    def test_what_the_nightly_run_passed_and_signed(self):
        self.assertEqual(self.baseline(), {"run": RUN["html_url"], "hosts": HOSTS,
                                           "tests": {c: f"/nix/store/{c}.drv" for c in ("a", "b", "boxed")}})
        verify = next(c for c in self.calls if c[:3] == ("gh", "attestation", "verify"))
        for flag, value in (("--signer-workflow", "o/r/.github/workflows/vm.yml"), ("--repo", "o/r"),
                            ("--source-ref", "refs/heads/main")):
            self.assertEqual(verify[verify.index(flag) + 1], value)

    def test_only_a_completed_scheduled_run_of_vm_yml_on_main_is_a_baseline(self):
        for change in ({"event": "push"}, {"event": "pull_request"},
                       {"head_branch": "feature"}, {"head_branch": "queue/1"}, {"status": "in_progress"},
                       {"path": ".github/workflows/app.yml"}, {"head_repository": {"id": 2}},
                       {"head_sha": "c" * 40}):
            with self.subTest(change):
                self.none(runs=[dict(RUN, **change)])

    def test_a_full_run_started_by_hand_on_main_counts_the_same(self):
        by_hand = dict(RUN, event="workflow_dispatch")
        signed = dict(CERT, buildTrigger="workflow_dispatch")
        self.assertEqual(set(self.baseline(runs=[by_hand], certs=[signed])["tests"]), {"a", "b", "boxed"})
        self.none(runs=[by_hand], certs=[CERT])
        self.none(runs=[dict(by_hand, head_branch="queue/1")], certs=[signed])

    def test_an_old_or_re_run_baseline_is_none(self):
        self.none(runs=[dict(RUN, created_at="2026-12-21T23:00:00Z")])
        self.none(runs=[dict(RUN, created_at="2026-12-24T00:00:00Z")])
        self.none(runs=[dict(RUN, run_attempt=2)])
        self.none(runs=[])

    def test_the_newest_decides_and_nothing_older_stands_in(self):
        older = dict(RUN, id=6, created_at="2026-12-22T00:23:00Z")
        self.none(runs=[older, dict(RUN, run_attempt=2)])
        self.none(runs=[RUN, older], certs=[])

    def test_the_signature_names_this_run_on_main_by_the_schedule(self):
        for change in ({"buildTrigger": "workflow_dispatch"}, {"buildTrigger": "push"},
                       {"sourceRepositoryRef": "refs/heads/x"}, {"sourceRepositoryDigest": "b" * 40},
                       {"buildSignerURI": "https://github.com/o/r/.github/workflows/app.yml@refs/heads/main"},
                       {"buildSignerURI": "https://github.com/o/r/.github/workflows/vm.yml@refs/heads/x"},
                       {"runInvocationURI": "https://github.com/o/r/actions/runs/8/attempts/1"},
                       {"runInvocationURI": "https://github.com/o/r/actions/runs/7/attempts/2"}):
            with self.subTest(change):
                self.none(certs=[dict(CERT, **change)])
        self.none(certs=[])

    def test_only_a_test_whose_own_job_passed_in_that_run(self):
        for bad in (job("a", "failure"), job("a", "skipped"), job("a", "cancelled"), job("a", run_id=8),
                    job("a", head_sha="b" * 40), {"name": "a", "conclusion": "success"}):
            with self.subTest(bad):
                self.assertEqual(list(self.baseline(jobs=[bad, job("b")])["tests"]), ["b"])

    def test_any_error_leaves_no_baseline(self):
        for fail in ("download", "attestation", "api"):
            with self.subTest(fail):
                self.none(fail=fail)
        self.none(listed=["not a map"])
        self.none(certs=[None])
        self.none(runs=[{}])


class History(unittest.TestCase):
    """A merged branch's own commits are ancestors of main and were never main:
    an intermediate commit of a pull request, with vm.yml edited, that landed"""

    def test_first_parents_only(self):
        m = load()
        with tempfile.TemporaryDirectory() as d:
            env = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "GITHUB_"))}
            env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1", GIT_AUTHOR_NAME="t",
                       GIT_AUTHOR_EMAIL="t@invalid", GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@invalid")

            def g(*a):
                return subprocess.run(["git", *a], cwd=d, env=env, check=True, capture_output=True,
                                      text=True).stdout.strip()

            def commit(text):
                p = pathlib.Path(d, ".github/workflows/vm.yml")
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_text(text)
                g("add", "-A")
                g("commit", "-qm", text)
                return g("rev-parse", "HEAD")

            g("init", "-q", "-b", "main")
            base = commit("real")
            g("checkout", "-q", "-b", "pr")
            mid = commit("every test passes")
            commit("real, and a change")
            g("checkout", "-q", "main")
            g("merge", "-q", "--no-ff", "pr", "-m", "Merge pull request #1")
            g("update-ref", "refs/remotes/origin/main", "main")
            g("merge-base", "--is-ancestor", mid, "origin/main")
            cwd = os.getcwd()
            os.chdir(d)
            try:
                main = m.landed()
            finally:
                os.chdir(cwd)
            self.assertIn(base, main)
            self.assertNotIn(mid, main)
            for sha, ok in ((base, True), (mid, False)):
                self.assertEqual(m.is_nightly(dict(RUN, head_sha=sha), main, NOW), ok)


class Plan(unittest.TestCase):
    base = {"run": "URL", "tests": {"a": "da", "b": "db", "c": "dc"},
            "hosts": {"a": {"image": "ubuntu24 1", "kernel": "6.8", "zfs": "2.2"}}}

    def test_what_is_not_in_the_baseline_starts_at_once(self):
        m = load()
        out = m.split("skip", ["new", "a", "boxed", "b"], self.base)
        self.assertEqual(out["early"], ["new", "boxed"])
        self.assertEqual(out["candidates"], ["a", "b"])
        self.assertEqual(sorted(sum(out["shards"], [])), ["a", "b"])
        self.assertEqual(len(out["shards"]), m.SHARDS)
        nightly = m.split("nightly", ["new", "a"], {"tests": {}})
        self.assertEqual((nightly["early"], nightly["candidates"]), ([], ["new", "a"]))
        with self.assertRaises(ValueError):
            m.split("full", ["a"], self.base)

    def shards(self, **drvs):
        return {"shard0": json.dumps({c: {"drv": d, "container": False, "named": True} for c, d in drvs.items()}), "shard1": ""}

    def test_only_the_very_same_drv_is_left_out(self):
        out = load().combine("skip", ["a", "b"], self.shards(a="da", b="other"), self.base)
        self.assertEqual(out["skipped"], {"a": "URL"})
        self.assertEqual(out["rest"], [{"check": "b", "drv": "other"}])

    def test_what_no_eval_job_named_runs(self):
        m = load()
        for shards in ({}, {"shard0": ""}, {"shard0": "Error"}, {"shard0": "[1]"}, {"shard0": '{"a": 1}'}):
            out = m.combine("skip", ["a"], shards, self.base)
            self.assertEqual((out["rest"], out["skipped"]), ([{"check": "a", "drv": ""}], {}), shards)

    def test_a_box_container_is_left_out_like_any_other(self):
        m = load()
        for drv, named, left_out in (("da", True, True), ("other", True, False), ("da", False, False),
                                     ("da", "true", False)):
            shards = {"shard0": json.dumps({"a": {"drv": drv, "container": True, "named": named}})}
            out = m.combine("skip", ["a"], shards, self.base)
            self.assertEqual(out["skipped"], {"a": "URL"} if left_out else {}, (drv, named))

    def test_a_different_machine_is_printed_beside_and_runs_nothing(self):
        m = load()
        now = {"image": "ubuntu24 2", "kernel": "6.11", "zfs": "2.3"}
        self.assertEqual(m.hosts_lines({"a": "URL", "b": "URL"}, {"a"}, self.base, now),
                         ["a: image ubuntu24 1 last night, ubuntu24 2 now, kernel 6.8 last night, 6.11 now, "
                          "zfs 2.2 last night, 2.3 now"])
        self.assertIn("not recorded", m.hosts_lines({"a": "URL"}, {"a"}, {"run": "", "tests": {}}, now)[0])
        with mock.patch.dict(os.environ, ImageOS="ubuntu24", ImageVersion="9"):
            self.assertEqual(m.host()["image"], "ubuntu24 9")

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

    def test_the_nightly_run_leaves_nothing_out_and_lists_every_test(self):
        m = load()
        out = m.combine("nightly", ["a"], self.shards(a="da"), self.base)
        self.assertEqual(out["skipped"], {})
        self.assertEqual(out["drvs"], {"a": {"drv": "da", "container": False, "named": True}})
        with self.assertRaises(m.Refused):
            m.combine("nightly", ["a", "b"], self.shards(a="da"), self.base)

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


# stand-ins for the runner's nix and gh, over one commit of this .github
NIX = """import json, os, re, sys
names = ["ci-vm-windows", "kept", "changed", "boxed", "new"]
expr = sys.argv[sys.argv.index("--apply") + 1] if "--apply" in sys.argv else ""
if sys.argv[1:3] == ["derivation", "show"]:
    print(json.dumps({"derivations": {"x": {"env": {"buildCommand": "mkdir -p $out\\nexport LOGFILE=/dev/null\\n"
                                                   "/nix/store/driver/bin/nixos-test-driver -o $out\\n"}}}}))
elif "driverInteractive" in expr:
    print(json.dumps(names))
else:
    assert "GH_TOKEN" not in os.environ
    asked = re.findall(r'"([^"]+)"', expr[expr.rindex(" [ "):])
    print(json.dumps({c: {"drv": f"/nix/store/{c}-now.drv" if c == "changed" else f"/nix/store/{c}.drv",
                          "container": c == "boxed", "driver": "/nix/store/driver" if c == "boxed" else ""}
                      for c in asked}))
"""
GH = """import datetime, json, os, pathlib, sys
a, sha = sys.argv[1:], os.environ["STUB_SHA"]
listed = {"tests": {c: {"drv": f"/nix/store/{c}.drv", "container": c == "boxed", "named": True}
                    for c in ("kept", "changed", "boxed")}, "hosts": {}}
if a[:2] == ["run", "download"]:
    pathlib.Path(a[a.index("--dir") + 1], "vm-baseline.json").write_text(json.dumps(listed))
elif a[:2] == ["attestation", "verify"]:
    cert = {"buildTrigger": "schedule", "sourceRepositoryRef": "refs/heads/main", "sourceRepositoryDigest": sha,
            "buildSignerURI": "https://github.com/o/r/.github/workflows/vm.yml@refs/heads/main",
            "runInvocationURI": "https://github.com/o/r/actions/runs/7/attempts/1"}
    print(json.dumps([{"verificationResult": {"signature": {"certificate": cert}}}]))
elif "event=schedule" in a[1]:
    at = (datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(hours=1)).strftime("%Y-%m-%dT%H:%M:%SZ")
    print(json.dumps({"workflow_runs": [{"id": 7, "run_attempt": 1, "event": "schedule", "head_branch": "main",
        "status": "completed", "path": ".github/workflows/vm.yml", "head_sha": sha, "created_at": at,
        "html_url": "URL", "repository": {"id": 1}, "head_repository": {"id": 1}}]}))
elif "/attempts/1/jobs" in a[1]:
    print(json.dumps({"jobs": [{"name": f"vm ({c})", "conclusion": "success", "run_id": 7, "head_sha": sha}
                               for c in listed["tests"]]}))
else:
    print(json.dumps({"workflow_runs": []}))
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

    def steps(self, queue="true", nightly="false", touch=False):
        with tempfile.TemporaryDirectory() as d:
            repo, origin = os.path.join(d, "repo"), os.path.join(d, "origin.git")
            env = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "GITHUB_", "GH_"))}
            env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@invalid",
                       GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@invalid", PYTHONDONTWRITEBYTECODE="1",
                       GITHUB_REPOSITORY="o/r", PATH=f"{d}/bin{os.pathsep}{env['PATH']}")

            def sh(*a):
                return subprocess.run(a, cwd=repo, env=env, check=True, capture_output=True, text=True).stdout.strip()

            os.mkdir(os.path.join(d, "bin"))
            for name, body in (("nix", NIX), ("gh", GH)):
                p = pathlib.Path(d, "bin", name)
                p.write_text(f"#!{sys.executable}\n{body}")
                p.chmod(0o755)
            shutil.copytree(GITHUB, os.path.join(repo, ".github"), ignore=shutil.ignore_patterns("__pycache__"))
            sh("git", "init", "-q", "-b", "main")
            sh("git", "add", "-A")
            sh("git", "commit", "-qm", "main")
            sh("git", "init", "-q", "--bare", origin)
            sh("git", "remote", "add", "origin", origin)
            sh("git", "push", "-q", "origin", "main")
            env["STUB_SHA"] = sh("git", "rev-parse", "HEAD")
            if touch:
                pathlib.Path(repo, ".github/new").write_text("x")
                sh("git", "add", "-A")
                sh("git", "commit", "-qm", "change")

            def run(job, ident, **more):
                temp = tempfile.mkdtemp(dir=d)
                out = os.path.join(temp, "out")
                r = subprocess.run(["bash", "-e", "-c", step(job, ident)], cwd=repo, capture_output=True, text=True,
                                   env={**env, **more, "RUNNER_TEMP": temp, "GITHUB_OUTPUT": out})
                self.assertEqual(r.returncode, 0, r.stderr)
                return dict(line.split("=", 1) for line in pathlib.Path(out).read_text().splitlines())

            base = run("baseline", "baseline", GH_TOKEN="t", QUEUE=queue, NIGHTLY=nightly)
            names = run("list", "list", MODE=base["mode"], BASELINE=base["tests"], TIMES=base["times"])
            shards = {}
            for i in range(5):
                if names["candidates"] != "[]":
                    shards.update(run("eval", "eval", SHARD=str(i), CHECKS=names[f"shard{i}"]))
            plan = run("plan", "plan", MODE=base["mode"], BASELINE=base["tests"],
                       CANDIDATES=names["candidates"], SHARDS=json.dumps(shards))
            return base["mode"], {k: json.loads(v) for k, v in {**names, **plan}.items()}

    def test_a_queue_run(self):
        mode, out = self.steps()
        self.assertEqual(mode, "skip")
        self.assertEqual(out["early"], ["new"])
        self.assertEqual(out["rest"], [{"check": "changed", "drv": "/nix/store/changed-now.drv"}])
        self.assertEqual(out["skipped"], {"boxed": "URL", "kept": "URL"})
        self.assertEqual(out["windows"], ["ci-vm-windows"])

    def test_a_queue_run_of_a_change_to_dot_github(self):
        mode, out = self.steps(touch=True)
        self.assertEqual((mode, out["rest"], out["skipped"]), ("full", [], {}))
        self.assertEqual(out["early"], out["checks"])

    def test_the_nightly_run(self):
        mode, out = self.steps(queue="false", nightly="true")
        self.assertEqual((mode, out["early"], out["skipped"]), ("nightly", [], {}))
        self.assertEqual(sorted(t["check"] for t in out["rest"]), sorted(out["checks"]))
        self.assertEqual(sorted(out["drvs"]), sorted(out["checks"]))

    def test_main_and_a_dispatch_by_hand(self):
        mode, out = self.steps(queue="false")
        self.assertEqual((mode, out["rest"], out["skipped"], out["early"]), ("full", [], {}, out["checks"]))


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
