#!/usr/bin/env python3
# Which VM tests a run of vm.yml runs (docs/design/ci.md, VM tests: what did
# not change). A test is its derivation: the same .drv has the same inputs.
# The merge queue's run leaves out a test only when main's nightly run passed
# that very derivation. Everything else, and any error, runs the test.
#   vm-plan.py flake                                   the flake reference of every eval and build
#   vm-plan.py eval '<checks>'                         {check: {drv, container}}
#   vm-plan.py baseline                                what main's last nightly passed
#   vm-plan.py split <mode> '<checks>' '<baseline>'
#   vm-plan.py combine <mode> '<candidates>' '<shards>' '<baseline>'
# mode: skip (the queue) or nightly (every test, its drv listed and signed).
# Every other run of vm.yml runs every test and needs neither.
# The token is read by `baseline` alone, which evaluates nothing; `eval` runs
# the change's flake and gets no token.
import json
import os
import subprocess
import sys
import tempfile
from datetime import datetime, timedelta, timezone

REPO = os.environ.get("GITHUB_REPOSITORY", "David-Bascom05/Commonty")
SERVER = os.environ.get("GITHUB_SERVER_URL", "https://github.com")
SIGNER = ".github/workflows/vm.yml"
# a baseline older than this is none: a nightly run was missed
MAX_AGE = timedelta(hours=36)
# checks one nix process evaluates: six at a time were killed at 16 GB
CHUNK = 3
# the eval jobs (vm.yml's matrix has as many)
SHARDS = 5


class Refused(Exception):
    pass


def run(*args, env=None):
    r = subprocess.run(args, capture_output=True, text=True, env=env, timeout=900)
    if r.returncode:
        raise Refused(f"{' '.join(args[:4])}: {r.stderr.strip()[-2000:]}")
    return r.stdout


def api(path):
    return json.loads(run("gh", "api", path))


def git(*args):
    return run("git", *args).strip()


def flake(root=None, sha=None):
    """The one flake reference: the commit alone, read the same from a shallow
    clone or a whole one (no revCount either way), so the eval job, the test
    job and the nightly see the same source and name the same drv"""
    root = root or git("rev-parse", "--show-toplevel")
    sha = sha or git("-C", root, "rev-parse", "HEAD")
    return f"git+file://{root}?shallow=1&rev={sha}"


def evaluate(checks, ref=None):
    ref = f"{ref or flake()}#checks.x86_64-linux"
    # the evaluated code is a change's own: no token in its environment
    env = {k: v for k, v in os.environ.items() if k not in ("GH_TOKEN", "GITHUB_TOKEN")}
    out = {}
    for i in range(0, len(checks), CHUNK):
        names = " ".join(json.dumps(c) for c in checks[i:i + CHUNK])
        expr = ("cs: builtins.listToAttrs (map (n: { name = n; value = { drv = cs.${n}.drvPath; "
                "container = cs.${n} ? config && cs.${n}.config.containers != { }; }; }) [ " + names + " ])")
        out.update(json.loads(run("nix", "eval", "--json", "--no-write-lock-file", ref, "--apply", expr, env=env)))
        print(f"evaluated {names}", file=sys.stderr, flush=True)
    return out


def landed():
    """main's own history, first parents only: a merged branch's own commits
    are ancestors of main too, and were never main"""
    return set(git("rev-list", "--first-parent", "origin/main").split())


def nightly_runs():
    runs = api(f"repos/{REPO}/actions/workflows/vm.yml/runs?event=schedule&branch=main&status=completed&per_page=20")
    return runs["workflow_runs"]


def is_nightly(r, main, now):
    """GitHub's own data says this is main's scheduled run, recent enough"""
    age = now - datetime.fromisoformat(r["created_at"].replace("Z", "+00:00"))
    return (r.get("event") == "schedule" and r.get("head_branch") == "main" and r.get("status") == "completed"
            and (r.get("path") or "").split("@")[0] == SIGNER
            and r["repository"]["id"] == r["head_repository"]["id"]
            and r.get("head_sha") in main and timedelta(0) <= age <= MAX_AGE)


def download(run_id, attempt, into):
    run("gh", "run", "download", str(run_id), "--repo", REPO, "--name", f"vm-baseline-{attempt}", "--dir", into)
    return os.path.join(into, "vm-baseline.json")


def verified(path, r, main):
    """the file is signed by vm.yml, run by the schedule on main, in this very
    run and attempt, at a commit main itself was"""
    out = json.loads(run("gh", "attestation", "verify", path, "--repo", REPO, "--signer-workflow",
                         f"{REPO}/{SIGNER}", "--source-ref", "refs/heads/main", "--deny-self-hosted-runners",
                         "--format", "json"))
    invocation = f"{SERVER}/{REPO}/actions/runs/{r['id']}/attempts/{r['run_attempt']}"
    for a in out:
        c = a["verificationResult"]["signature"]["certificate"]
        if (c.get("buildTrigger") == "schedule" and c.get("sourceRepositoryRef") == "refs/heads/main"
                and c.get("buildSignerURI") == f"{SERVER}/{REPO}/{SIGNER}@refs/heads/main"
                and c.get("sourceRepositoryDigest") == r["head_sha"] and r["head_sha"] in main
                and c.get("runInvocationURI") == invocation):
            return True
    return False


def passed(r):
    """the tests whose own matrix job passed in this run and attempt"""
    out, page = set(), 1
    while True:
        jobs = api(f"repos/{REPO}/actions/runs/{r['id']}/attempts/{r['run_attempt']}/jobs"
                   f"?per_page=100&page={page}")["jobs"]
        for j in jobs:
            name = j.get("name") or ""
            if (name.startswith("vm (") and name.endswith(")") and j.get("conclusion") == "success"
                    and j.get("run_id") == r["id"] and j.get("head_sha") == r["head_sha"]):
                out.add(name[4:-1])
        if len(jobs) < 100:
            return out
        page += 1


def baseline(now=None):
    """{"run": url, "tests": {check: drv}} from the newest nightly run alone.
    A test counts when the signed list holds it, it is not a box container
    (those run as root on the runner's own kernel) and its job passed"""
    none = {"run": "", "tests": {}}
    try:
        main = landed()
        now = now or datetime.now(timezone.utc)
        runs = [r for r in nightly_runs() if is_nightly(r, main, now)]
        if not runs:
            print(f"::warning::no nightly run of main within {MAX_AGE}: every test runs", file=sys.stderr)
            return none
        r = max(runs, key=lambda r: (r["created_at"], r["id"]))
        # a run someone re-ran could have been re-run until it passed
        if r["run_attempt"] != 1:
            print(f"::warning::the newest nightly run was run again: every test runs", file=sys.stderr)
            return none
        with tempfile.TemporaryDirectory() as d:
            path = download(r["id"], r["run_attempt"], d)
            if not verified(path, r, main):
                print("::warning::the nightly run's list is not signed by it: every test runs", file=sys.stderr)
                return none
            with open(path) as f:
                listed = json.load(f)
        ok = passed(r)
        return {"run": r["html_url"], "tests": {c: t["drv"] for c, t in listed.items()
                                                if c in ok and t["container"] is False}}
    except (Refused, OSError, subprocess.TimeoutExpired, KeyError, TypeError, ValueError, AttributeError) as e:
        print(f"::warning::no baseline, every test runs: {e}", file=sys.stderr)
        return none


def split(mode, checks, base):
    """what starts at once, without a drv, and what the eval jobs evaluate.
    checks come ordered, the longest first (vm-order.py), and stay so"""
    if mode == "nightly":
        candidates = list(checks)
    elif mode == "skip":
        candidates = [c for c in checks if c in base["tests"]]
    else:
        raise ValueError(f"no mode {mode}")
    early = [c for c in checks if c not in candidates]
    # dealt round, so every eval job evaluates about as many
    return {"early": early, "candidates": candidates, "shards": [candidates[i::SHARDS] for i in range(SHARDS)]}


def combine(mode, candidates, shards, base):
    """rest: [{check, drv}] to run after all; skipped: {check: run url}.
    shards: what each eval job printed, a JSON text or "" when it failed"""
    drvs = {}
    for text in shards.values():
        try:
            drvs.update({c: {"drv": t["drv"], "container": t["container"]} for c, t in json.loads(text).items()})
        except (ValueError, KeyError, TypeError, AttributeError):
            continue
    rest, skipped = [], {}
    for c in candidates:
        t = drvs.get(c)
        if t is None:
            if mode == "nightly":
                raise Refused(f"{c} was not evaluated: the nightly run lists every test")
            rest.append({"check": c, "drv": ""})
        elif mode == "skip" and t["container"] is False and base["tests"].get(c) == t["drv"]:
            skipped[c] = base["run"]
        else:
            rest.append({"check": c, "drv": t["drv"]})
    listed = {c: drvs[c] for c in candidates} if mode == "nightly" else {}
    return {"rest": rest, "skipped": skipped, "drvs": listed}


def emit(**values):
    lines = [f"{k}={v if isinstance(v, str) else json.dumps(v, separators=(',', ':'), sort_keys=True)}"
             for k, v in values.items()]
    print("\n".join(lines))


def main():
    cmd, args = sys.argv[1], sys.argv[2:]
    if cmd == "flake":
        print(flake())
    elif cmd == "eval":
        print(json.dumps(evaluate(json.loads(args[0])), separators=(",", ":")))
    elif cmd == "baseline":
        print(json.dumps(baseline(), separators=(",", ":")))
    elif cmd == "split":
        out = split(args[0], json.loads(args[1]), json.loads(args[2]))
        emit(early=out["early"], candidates=out["candidates"], **{f"shard{i}": s for i, s in enumerate(out["shards"])})
    elif cmd == "combine":
        out = combine(args[0], json.loads(args[1]), json.loads(args[2]), json.loads(args[3]))
        for t in out["rest"]:
            print(f"{t['check']}: runs", file=sys.stderr)
        for c, u in out["skipped"].items():
            print(f"{c}: passed as this very derivation in {u}", file=sys.stderr)
        emit(**out)
    else:
        raise SystemExit(f"vm-plan.py: no command {cmd}")


if __name__ == "__main__":
    try:
        main()
    except Refused as e:
        sys.exit(f"::error::{e}")
