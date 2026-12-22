#!/usr/bin/env python3
# Which VM tests a run of vm.yml runs, and which stand on an earlier pass of
# the very same test (docs/design/ci.md, VM tests: a test already passed).
# A test is its derivation: the same .drv has the same inputs, so a test
# whose drv passed before, in a run whose code we trust, is not run again.
#   vm-plan.py eval '<json list of checks>'   {check: {drv, container}}, a few checks a process
#   vm-plan.py record <drvs.json>             the check run the list job leaves: what it evaluated
#   vm-plan.py plan <drvs.json> <mode>        mode: proofs (queue, main) | all (nightly, by hand)
#                                             prints {"run": [...], "proven": {check: run url}}
#
# What a proof is, and what is trusted (vm.yml runs main's copy of this file):
# - a run of vm.yml in this repository, on main (a push, the nightly, a
#   dispatch) or on a queue branch the queue dispatched;
# - whose commit landed (an ancestor of main), or whose .github is byte for
#   byte main's: a run made by code that is main's code, never a pull
#   request's own edited workflow or script;
# - which drv each test was is that run's list job's `vm-drvs` check run,
#   written with a token only the list job holds (checks: write), never by
#   a test job: the tests that run as root on the runner hold no token that
#   writes anything another run reads, and no artifact is believed;
# - the job is that run's own matrix job for the test, matched by run id and
#   commit, its latest attempt, and it passed;
# - a container test (tests/lib/box-container.nix, outside the Nix sandbox)
#   counts only when the proof run's runner image, kernel and ZFS module
#   were this run's.
# A proof that cannot be read means the test runs.
import json
import os
import subprocess
import sys

REPO = os.environ.get("GITHUB_REPOSITORY", "David-Bascom05/Commonty")
QUEUE_BOT = "github-actions[bot]"
ACTIONS_APP = "github-actions"
RECORD = "vm-drvs"
# the runs looked at for proofs, newest first
RECENT = int(os.environ.get("VM_PLAN_RECENT", "40"))
# checks a nix process evaluates: all of them at once took over 12 GB
CHUNK = int(os.environ.get("VM_PLAN_CHUNK", "6"))
# what decides how a run tests: a change to any of it is a run of its own
TRUSTED = [".github"]


def api(path):
    r = subprocess.run(["gh", "api", path], capture_output=True, text=True)
    if r.returncode:
        raise RuntimeError(f"{path}: {r.stderr.strip()}")
    return json.loads(r.stdout)


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True)


def evaluate(checks, flake=".#checks.x86_64-linux"):
    out = {}
    for i in range(0, len(checks), CHUNK):
        names = " ".join(json.dumps(c) for c in checks[i:i + CHUNK])
        expr = ("cs: builtins.listToAttrs (map (n: { name = n; value = { drv = cs.${n}.drvPath; "
                "container = cs.${n} ? config && cs.${n}.config.containers != { }; }; }) [ " + names + " ])")
        r = subprocess.run(["nix", "eval", "--json", flake, "--apply", expr], capture_output=True, text=True)
        if r.returncode:
            raise SystemExit(f"evaluating {names}: {r.stderr.strip()[-2000:]}")
        out.update(json.loads(r.stdout))
    return out


def facts():
    """what a container test runs on besides its derivation"""
    try:
        with open("/sys/module/zfs/version") as f:
            zfs = f.read().strip()
    except OSError:
        zfs = "none"
    return {"image": f"{os.environ.get('ImageOS', '')} {os.environ.get('ImageVersion', '')}",
            "kernel": os.uname().release, "zfs": zfs}


def genuine(run):
    if os.path.basename((run.get("path") or "").split("@")[0]) != "vm.yml":
        return False
    if (run.get("repository") or {}).get("id") != (run.get("head_repository") or {}).get("id"):
        return False
    branch, event = run.get("head_branch") or "", run.get("event")
    actor = (run.get("triggering_actor") or {}).get("login")
    return ((branch == "main" and event in ("push", "schedule", "workflow_dispatch"))
            or (branch.startswith("queue/") and event == "workflow_dispatch" and actor == QUEUE_BOT))


class Git:
    """main as this run sees it, and what a proof run's commit holds"""

    def __init__(self, main="origin/main"):
        self.main = main

    def have(self, sha):
        if git("cat-file", "-e", f"{sha}^{{commit}}").returncode == 0:
            return True
        return git("fetch", "-q", "origin", sha).returncode == 0

    def landed(self, sha):
        return self.have(sha) and git("merge-base", "--is-ancestor", sha, self.main).returncode == 0

    def same_code(self, sha):
        return self.have(sha) and git("diff", "--quiet", sha, self.main, "--", *TRUSTED).returncode == 0


def trusted(run, g):
    sha = run.get("head_sha") or ""
    return run.get("head_branch") == "main" or g.landed(sha) or g.same_code(sha)


def recorded(run, get):
    """the drvs the proof run's list job evaluated, from its own check run"""
    checks = get(f"repos/{REPO}/commits/{run['head_sha']}/check-runs?check_name={RECORD}&per_page=100")["check_runs"]
    for c in checks:
        if (c.get("app") or {}).get("slug") != ACTIONS_APP or c.get("external_id") != str(run["id"]):
            continue
        try:
            rec = json.loads((c.get("output") or {}).get("summary") or "")
        except ValueError:
            continue
        if rec.get("run") == run["id"] and isinstance(rec.get("drvs"), dict):
            return rec
    return None


def passed(run, get):
    """the tests whose job in this very run passed, by each job's latest attempt"""
    jobs = get(f"repos/{REPO}/actions/runs/{run['id']}/jobs?filter=all&per_page=100")["jobs"]
    latest = {}
    for j in jobs:
        name = j.get("name") or ""
        if not (name.startswith("vm (") and name.endswith(")")):
            continue
        if j.get("run_id") != run["id"] or j.get("head_sha") != run.get("head_sha"):
            continue
        if name not in latest or (j.get("run_attempt") or 0) > (latest[name].get("run_attempt") or 0):
            latest[name] = j
    return {n[4:-1] for n, j in latest.items() if j.get("conclusion") == "success"}


def proofs(drvs, get=api, g=None, runner=None):
    """check -> url of a trusted run in which that very drv passed"""
    g = g or Git()
    runner = runner if runner is not None else facts()
    found = {}
    runs = get(f"repos/{REPO}/actions/workflows/vm.yml/runs?status=completed&per_page={RECENT}")["workflow_runs"]
    for run in runs:
        if len(found) == len(drvs):
            break
        try:
            if not genuine(run) or not trusted(run, g):
                continue
            rec = recorded(run, get)
            if not rec:
                continue
            ok = passed(run, get)
        except (RuntimeError, KeyError, ValueError, TypeError) as e:
            print(f"::warning::run {run.get('id')} not read: {e}", file=sys.stderr)
            continue
        for check, d in drvs.items():
            if check in found or check not in ok:
                continue
            r = rec["drvs"].get(check) or {}
            if r.get("drv") != d["drv"] or bool(r.get("container")) != bool(d["container"]):
                continue
            if d["container"] and rec.get("runner") != runner:
                continue
            found[check] = run.get("html_url") or f"https://github.com/{REPO}/actions/runs/{run['id']}"
    return found


def plan(drvs, mode, get=api, g=None, runner=None):
    proven = {}
    if mode == "proofs":
        try:
            proven = proofs(drvs, get, g, runner)
        except (RuntimeError, KeyError, ValueError) as e:
            print(f"::warning::earlier passes not read, every test runs: {e}", file=sys.stderr)
    return {"run": [c for c in sorted(drvs) if c not in proven], "proven": proven}


def main():
    cmd, args = sys.argv[1], sys.argv[2:]
    if cmd == "eval":
        print(json.dumps(evaluate(json.loads(args[0]))))
    elif cmd == "record":
        with open(args[0]) as f:
            drvs = json.load(f)
        run = int(os.environ["GITHUB_RUN_ID"])
        print(json.dumps({"name": RECORD, "head_sha": os.environ["GITHUB_SHA"], "external_id": str(run),
                          "status": "completed", "conclusion": "neutral",
                          "output": {"title": f"the VM tests' derivations, run {run}",
                                     "summary": json.dumps({"run": run, "drvs": drvs, "runner": facts()})}}))
    elif cmd == "plan":
        with open(args[0]) as f:
            drvs = json.load(f)
        if args[1] not in ("proofs", "all"):
            raise SystemExit(f"no mode {args[1]}")
        out = plan(drvs, args[1])
        for c in out["run"]:
            print(f"{c}: runs", file=sys.stderr)
        for c, u in out["proven"].items():
            print(f"{c}: passed as this very derivation in {u}", file=sys.stderr)
        print(json.dumps(out, separators=(",", ":")))
    else:
        raise SystemExit(f"vm-plan.py: no command {cmd}")


if __name__ == "__main__":
    main()
