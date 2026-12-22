#!/usr/bin/env python3
# Which VM tests a run of vm.yml runs, and which stand on an earlier pass of
# the very same test (docs/design/ci.md, VM tests: a test already passed).
# A test is its derivation: the same .drv has the same inputs.
#   vm-plan.py flake                          the flake reference every eval and build uses
#   vm-plan.py eval '<json list of checks>'   {check: {drv, container}}, a few checks a process
#   vm-plan.py plan <drvs.json> <mode>        mode: proofs (queue, main) | all (nightly, by hand)
#                                             prints {"run": [...], "proven": {check: run url}}
#
# A proof rests on two things alone, neither written by a workflow:
# - GitHub's own data on a run of vm.yml in this repository (a push, the
#   nightly, a dispatch, or the queue's dispatch by GitHub Actions' token)
#   whose commit has landed (an ancestor of main), and that run's own matrix
#   job for the test, matched by run id and commit, passed at its latest
#   attempt (the job fails unless it built the drv its list job named);
# - the test's drv evaluated here and now at that commit, through the same
#   flake reference (flake()), equal to the drv this run wants.
# Nothing a run wrote is believed. A container test (tests/lib/
# box-container.nix) runs outside the Nix sandbox, on the runner's kernel
# and ZFS module, which GitHub's data does not give: it always runs. Any
# error on the way means the test runs.
import json
import os
import subprocess
import sys

REPO = os.environ.get("GITHUB_REPOSITORY", "David-Bascom05/Commonty")
QUEUE_BOT = "github-actions[bot]"
# the runs looked at for proofs, newest first
RECENT = int(os.environ.get("VM_PLAN_RECENT", "40"))
# checks a nix process evaluates: all of them at once took over 12 GB
CHUNK = int(os.environ.get("VM_PLAN_CHUNK", "6"))


def api(path):
    r = subprocess.run(["gh", "api", path], capture_output=True, text=True)
    if r.returncode:
        raise RuntimeError(f"{path}: {r.stderr.strip()}")
    return json.loads(r.stdout)


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True)


def flake(sha=None, root=None):
    """the one flake reference: the commit alone, read the same way from a
    shallow clone or a whole one (no revCount either way), so the list job,
    the test job and a later proof see the same source and the same drv"""
    root = root or git("rev-parse", "--show-toplevel").stdout.strip()
    sha = sha or git("-C", root, "rev-parse", "HEAD").stdout.strip()
    return f"git+file://{root}?shallow=1&rev={sha}"


def evaluate(checks, ref=None):
    ref = f"{ref or flake()}#checks.x86_64-linux"
    out = {}
    for i in range(0, len(checks), CHUNK):
        names = " ".join(json.dumps(c) for c in checks[i:i + CHUNK])
        expr = ("cs: builtins.listToAttrs (map (n: { name = n; value = { drv = cs.${n}.drvPath; "
                "container = cs.${n} ? config && cs.${n}.config.containers != { }; }; }) [ " + names + " ])")
        # the evaluated code is a change's own: no token in its environment
        env = {k: v for k, v in os.environ.items() if k not in ("GH_TOKEN", "GITHUB_TOKEN")}
        r = subprocess.run(["nix", "eval", "--json", ref, "--apply", expr], capture_output=True, text=True, env=env)
        if r.returncode:
            raise SystemExit(f"evaluating {names}: {r.stderr.strip()[-2000:]}")
        out.update(json.loads(r.stdout))
    return out


def genuine(run):
    if os.path.basename((run.get("path") or "").split("@")[0]) != "vm.yml":
        return False
    if (run.get("repository") or {}).get("id") != (run.get("head_repository") or {}).get("id"):
        return False
    event = run.get("event")
    actor = (run.get("triggering_actor") or {}).get("login")
    return event in ("push", "schedule") or (event == "workflow_dispatch" and actor == QUEUE_BOT)


class Git:
    """main as this run sees it: trust is a commit's, never a branch name's"""

    def __init__(self, main="origin/main"):
        self.main = main

    def have(self, sha):
        if git("cat-file", "-e", f"{sha}^{{commit}}").returncode == 0:
            return True
        return git("fetch", "-q", "origin", sha).returncode == 0

    def landed(self, sha):
        return bool(sha) and self.have(sha) and git("merge-base", "--is-ancestor", sha, self.main).returncode == 0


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


def at(sha, checks, evaluate_=None):
    """the checks' drvs at a commit, evaluated here through flake()"""
    if evaluate_:
        return evaluate_(sha, checks)
    return evaluate(checks, flake(sha))


def proofs(drvs, get=api, g=None, evaluate_=None):
    """check -> url of the newest landed run whose own job passed that very
    drv; each commit evaluated once, for all the tests it may prove"""
    g = g or Git()
    wanted = {c for c, d in drvs.items() if not d["container"]}
    runs = get(f"repos/{REPO}/actions/workflows/vm.yml/runs?status=completed&per_page={RECENT}")["workflow_runs"]
    need, taken = [], set()
    for run in runs:
        if taken == wanted:
            break
        try:
            if not genuine(run) or not g.landed(run.get("head_sha") or ""):
                continue
            ok = (passed(run, get) & wanted) - taken
        except (RuntimeError, KeyError, ValueError, TypeError) as e:
            print(f"::warning::run {run.get('id')} not read: {e}", file=sys.stderr)
            continue
        if ok:
            need.append((run, ok))
            taken |= ok
    found = {}
    for run, checks in need:
        try:
            there = at(run["head_sha"], sorted(checks), evaluate_)
        except (SystemExit, RuntimeError, ValueError, KeyError) as e:
            print(f"::warning::{run['head_sha'][:12]} not evaluated, its tests run: {e}", file=sys.stderr)
            continue
        for check in checks:
            d = there.get(check) or {}
            if d.get("drv") == drvs[check]["drv"] and not d.get("container"):
                found[check] = run.get("html_url") or f"https://github.com/{REPO}/actions/runs/{run['id']}"
    return found


def plan(drvs, mode, get=api, g=None, evaluate_=None):
    proven = {}
    if mode == "proofs":
        try:
            proven = proofs(drvs, get, g, evaluate_)
        except (RuntimeError, KeyError, ValueError) as e:
            print(f"::warning::earlier passes not read, every test runs: {e}", file=sys.stderr)
    return {"run": [c for c in sorted(drvs) if c not in proven], "proven": proven}


def main():
    cmd, args = sys.argv[1], sys.argv[2:]
    if cmd == "flake":
        print(flake())
    elif cmd == "eval":
        print(json.dumps(evaluate(json.loads(args[0]))))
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
