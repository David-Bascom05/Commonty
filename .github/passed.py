#!/usr/bin/env python3
# What an earlier queue run already passed, so that a queue run after a failed
# one does not do it all again (docs/design/ci.md, Merge queue). A job that
# tests carries a step "key <k>": the VM test's derivation, or a hash of what
# the job reads and what it was asked to do. Only GitHub's own record of runs,
# jobs and steps counts, never an artifact or a cache. A workflow runs main's
# copy of this file, so a change cannot loosen it for itself.
#   passed.py app       key and verdict for each of app.yml's jobs (job outputs)
#   passed.py storage   the same for storage.yml's tests
#   passed.py os        the same for os.yml's jobs
#   passed.py vm        passed={"vm (<check>)": [derivations]} for vm.yml
# Needs: GH_TOKEN with actions: read; a git directory holding HEAD (the commit
# under test) and origin/main, nothing checked out; BASE, the run's base.
import datetime
import hashlib
import json
import os
import re
import subprocess
import sys

REPO = os.environ.get("GITHUB_REPOSITORY", "David-Bascom05/Commonty")
QUEUE_BOT = "github-actions[bot]"
# nothing rests on an older pass
DAYS = 3
# pages of a hundred, and attempts of a run, read at most: more and nothing
# is taken (a failure further on would not be seen)
PAGES = 10
ATTEMPTS = 10
# jobs never taken from a pass, by their name's start: tests known to be flaky.
# (A key that both passed and failed is refused without being listed.)
FLAKY = ()
# left out of what a job reads: the VM tests' driver scripts, which cargo, the
# walk and the builds never open (.github/tests/test_passed.py holds that).
# storage.yml's coverage job does, and is never taken from a pass
VM_SCRIPTS = re.compile(r"^tests/.*\.py$")


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True, check=True).stdout


def api(path):
    r = subprocess.run(["gh", "api", path], capture_output=True, text=True, timeout=60)
    if r.returncode:
        raise RuntimeError(f"{path}: {r.stderr.strip()}")
    return json.loads(r.stdout)


def listed(path, of_what):
    """every entry of a paged list, or nothing at all"""
    out = []
    for page in range(1, PAGES + 1):
        got = api(f"{path}{'&' if '?' in path else '?'}per_page=100&page={page}")[of_what]
        out += got
        if len(got) < 100:
            return out
    raise RuntimeError(f"{path}: more than {PAGES} pages")


def key(job, asked, leave=VM_SCRIPTS):
    """A hash of the job, what it was asked to test, and every file of the tree
    it may read, the workflows and actions among them"""
    files = [line for line in git("ls-tree", "-r", "--full-tree", "HEAD").splitlines()
             if not (leave and leave.match(line.split("\t", 1)[1]))]
    return hashlib.sha256(json.dumps([job, asked, files]).encode()).hexdigest()[:40]


def when(stamp):
    return datetime.datetime.fromisoformat(stamp.replace("Z", "+00:00"))


def recorded(r, job, since):
    """what one job of a run says it tested: a pass of the last days, or a
    failure of any age the run list reaches"""
    done = job.get("completed_at")
    if job.get("run_id") != r["id"] or job.get("conclusion") not in ("success", "failure", "timed_out") or not done:
        return []
    ok = job["conclusion"] == "success"
    if ok and when(done) < since:
        return []
    out = []
    for s in job.get("steps") or []:
        m = re.fullmatch(r"key (vm [0-9a-z][0-9A-Za-z._+-]{20,}|[0-9a-f]{40})(?: of ([0-9]+))?", s.get("name") or "")
        if m and s.get("conclusion") == "success":
            out.append((r["id"], job["name"], m.group(1), ok, int(m.group(2) or 1)))
    return out


def records(workflow, ci, now=None):
    """[(run, job name, key, passed or not, its matrix's size)] of the queue's
    runs of a workflow whose .github is one of the trees `ci`: this commit's
    or main's"""
    now = now or datetime.datetime.now(datetime.timezone.utc)
    since = now - datetime.timedelta(days=DAYS)
    out, same = [], {}
    runs = listed(f"repos/{REPO}/actions/workflows/{workflow}.yml/runs?event=workflow_dispatch"
                  f"&created=%3E%3D{since.strftime('%Y-%m-%d')}", "workflow_runs")
    for r in runs:
        if ((r.get("path") or "").split("@")[0] != f".github/workflows/{workflow}.yml"
                or (r.get("repository") or {}).get("id") is None
                or r["repository"]["id"] != (r.get("head_repository") or {}).get("id")
                or not (r.get("head_branch") or "").startswith("queue/")
                or r.get("event") != "workflow_dispatch"
                or (r.get("triggering_actor") or {}).get("login") != QUEUE_BOT
                or str(r.get("id")) == os.environ.get("GITHUB_RUN_ID")):
            continue
        tree = (r.get("head_commit") or {}).get("tree_id")
        if tree not in same:
            same[tree] = any(e.get("path") == ".github" and e.get("sha") in ci
                             for e in api(f"repos/{REPO}/git/trees/{tree}")["tree"])
        if not same[tree]:
            continue
        if r["run_attempt"] > ATTEMPTS:
            raise RuntimeError(f"run {r['id']}: more than {ATTEMPTS} attempts")
        for attempt in range(1, r["run_attempt"] + 1):
            for job in listed(f"repos/{REPO}/actions/runs/{r['id']}/attempts/{attempt}/jobs", "jobs"):
                out += recorded(r, job, since)
    return out


def of(name, job):
    """Whether a job's name is this job's, or one of its matrix's"""
    return name == job or name.startswith(job + " (")


def hit(found, k, jobs):
    """The run that passed every one of these jobs, every leg of each matrix,
    on this key; None when none did, or any run failed one of them on it"""
    mine = [(run, name, ok, total) for run, name, got, ok, total in found
            if got == k and any(of(name, j) for j in jobs)]
    if any(not ok or (FLAKY and name.startswith(FLAKY)) for _, name, ok, _ in mine):
        return None

    def whole(run, job):
        legs = {name: total for r, name, _, total in mine if r == run and of(name, job)}
        return bool(legs) and len(legs) == max(legs.values())
    return next((run for run, _, _, _ in mine if all(whole(run, job) for job in jobs)), None)


def vm(found):
    """{job name: {derivation it passed: the run}}: those it also failed left
    out"""
    failed = {(name, k) for _, name, k, ok, _ in found if not ok}
    out = {}
    for run, name, k, ok, _ in found:
        flaky = bool(FLAKY) and name.startswith(FLAKY)
        if ok and (name, k) not in failed and not flaky and k.startswith("vm ") and name.startswith("vm ("):
            out.setdefault(name, {})[k] = run
    return dict(sorted(out.items()))


def asked(workflow, base):
    """{output name: (key, the jobs that must all have passed)}. What a queue
    run tests of a tree follows from the tree and its base, so the two are
    the key"""
    def one(job, jobs=None, leave=VM_SCRIPTS):
        return key(job, [base], leave), jobs or [job]
    if workflow == "app":
        # platforms: its tests on each system and Windows' lint
        return {"linux": one("linux"), "walk": one("walk"), "android": one("android"),
                "platforms": one("platforms", ["platforms", "platforms-lint"])}
    if workflow == "storage":
        return {"tests": one("tests")}
    # os.yml's jobs evaluate the whole flake: nothing is left out
    return {out: one(out.replace("_", "-"), leave=None) for out in ("boxes", "cargo_nix", "rust_checks", "ci_windows")}


def main():
    workflow = sys.argv[1]
    if workflow not in ("app", "storage", "os", "vm"):
        sys.exit(f"passed.py: no jobs of {workflow}")
    want = {} if workflow == "vm" else asked(workflow, os.environ.get("BASE", ""))
    found = []
    # only the queue's own runs are spared anything: never a tag, main or a
    # run by hand
    if os.environ.get("GITHUB_REF", "").startswith("refs/heads/queue/") and os.environ.get("GITHUB_EVENT_NAME") == "workflow_dispatch":
        try:
            found = records(workflow, git("rev-parse", "HEAD:.github", "origin/main:.github").split())
        except (RuntimeError, OSError, subprocess.SubprocessError, KeyError, TypeError, ValueError, AttributeError) as e:
            print(f"::warning::earlier passes not read, testing everything: {e}", file=sys.stderr)
    if workflow == "vm":
        print(f"passed={json.dumps(vm(found))}")
        return
    for name, (k, jobs) in want.items():
        run = hit(found, k, jobs)
        print(f"{name}_key={k}")
        print(f"{name}={str(run is not None).lower()}")
        # the release gates follow the pass back to the run that did it
        print(f"{name}_from={run or ''}")
        if run:
            print(f"::notice::{name}: passed in run {run} on the same input; not run", file=sys.stderr)


if __name__ == "__main__":
    main()
