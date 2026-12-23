#!/usr/bin/env python3
"""The release gate (docs/design/repository-ci.md, Continuous delivery): a commit
is released or deployed only when it is on main and GitHub ran every required
check for its push to main, and every one passed. Pending, failed, cancelled,
skipped where it must run, or missing all refuse.

The checks required are main's branch protection's, read from the branch
itself (`branches/main`), which any token may read, so GITHUB_TOKEN can; the
floor below holds whatever the protection says. The merge queue's own check,
which protection requires on pull requests' heads, is never on main's commits
and is left out: the floor's gate jobs stand for it.

  gate.py check <rev>          exit 0 when <rev> passed; says why not
  gate.py newest [--depth N]   the newest commit on main that passed, or nothing

GH_TOKEN (or GITHUB_TOKEN) authenticates, else `gh auth token`.
"""
import argparse
import json
import os
import re
import subprocess
import sys
import urllib.error
import time
import urllib.request

REPO = "David-Bascom05/Commonty"
# a test answers for GitHub on its own loopback address, never anywhere else
API = os.environ.get("COMMONTY_GITHUB_API", "https://api.github.com")
if not (API == "https://api.github.com" or re.fullmatch(r"http://127\.0\.0\.1:\d+", API)):
    sys.exit("COMMONTY_GITHUB_API may only name http://127.0.0.1:<port>")
# workflows that must have passed on the push to main whatever the protection names
FLOOR = [".github/workflows/app.yml", ".github/workflows/os.yml", ".github/workflows/proofs.yml", ".github/workflows/deps.yml",
         ".github/workflows/storage.yml"]
# their gate jobs, which must have passed in those runs whatever the protection
# names: main's protection now requires only the merge queue's check
QUEUE_CHECKS = {"queue-tested"}
FLOOR_CHECKS = {"app-required", "os-required", "proofs-required", "cargo-deny", "storage-required"}
# each floor workflow's gate job, which reports its jobs' results
GATE_OF = dict(zip(FLOOR, ["app-required", "os-required", "proofs-required", "cargo-deny", "storage-required"]))
FULL = re.compile(r"^[0-9a-f]{40}$")


class Refused(Exception):
    pass


# What one attempt of a workflow run says, from GitHub's own job data: the
# rule the merge queue (.github/queue.py imports it from here) and both
# release gates (this file, core/cli/src/releases/checks.rs) share, on the
# same cases (core/cli/src/releases/no_machine_cases.json). This file stays
# one file: the nightly install runs it alone (app/nightly/install.sh).
# - unread: no jobs, a job not finished, or no job named for the gate
# - clean: no job failed, was cancelled or timed out
# - no machine: the only failures are jobs GitHub never gave a machine (no
#   runner name, no step started, cancelled or failed) and the gate job that
#   reports them; not a result, and a later green attempt stands
# - failed: anything else; a job that got a machine and failed, was cancelled
#   or timed out is a result, and no later attempt makes it green
# A job with continue-on-error fails without failing its run, and GitHub's
# job data does not say which those are: none is in a floor workflow (the
# only one, vm.yml's vm-windows, is in queue.py's ADVISORY and vm is not in
# FLOOR; .github/tests/test_workflows.py holds both), so here every failure
# counts.
GREEN = ("success", "skipped", "neutral")


def unstarted(job):
    return (not job.get("runner_name") and not any(s.get("started_at") for s in job.get("steps") or [])
            and job.get("conclusion") in ("cancelled", "failure"))


def classify(jobs, gate):
    """("unread" | "clean" | "no machine" | "failed", the jobs given no machine)"""
    if not jobs or any(j.get("conclusion") is None for j in jobs) or not any(j.get("name") == gate for j in jobs):
        return "unread", []
    bad = [j for j in jobs if j.get("conclusion") not in GREEN]
    if not bad:
        return "clean", []
    lost = [j for j in bad if unstarted(j)]
    rest = [j for j in bad if j not in lost and j.get("name") != gate]
    if lost and not rest:
        return "no machine", [j.get("name") for j in lost]
    return "failed", []


def token():
    for name in ("GH_TOKEN", "GITHUB_TOKEN"):
        if os.environ.get(name):
            return os.environ[name].strip()
    try:
        return subprocess.run(["gh", "auth", "token"], capture_output=True, text=True, check=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return ""


class GitHub:
    def __init__(self, tok):
        self._token = tok

    def get(self, path):
        request = urllib.request.Request(f"{API}/{path}")
        request.add_header("Accept", "application/vnd.github+json")
        request.add_header("X-GitHub-Api-Version", "2022-11-28")
        request.add_header("User-Agent", "commonty-release-train")
        # the token goes to GitHub alone, never to a test's stand-in
        if self._token and API == "https://api.github.com":
            request.add_header("Authorization", f"Bearer {self._token}")
        # a 5xx or a dropped connection is asked again a few times (a night's
        # release is not lost to one 502); any other answer decides
        for wait in (5, 15, 45, None):
            try:
                with urllib.request.urlopen(request, timeout=60) as r:
                    return json.load(r)
            except urllib.error.HTTPError as e:
                if e.code < 500 or wait is None:
                    raise Refused(f"GitHub answered {e.code} for {path.split('?')[0]}") from None
                print(f"GitHub answered {e.code} for {path.split('?')[0]}: asking again in {wait} s", file=sys.stderr)
            except (urllib.error.URLError, TimeoutError, ConnectionError) as e:
                if wait is None:
                    raise Refused(f"GitHub not reached for {path.split('?')[0]}: {e}") from None
                print(f"GitHub not reached for {path.split('?')[0]}: asking again in {wait} s", file=sys.stderr)
            time.sleep(wait)

    def listed(self, path, key):
        out, page = [], 1
        while True:
            sep = "&" if "?" in path else "?"
            got = self.get(f"{path}{sep}per_page=100&page={page}")[key]
            out += got
            if len(got) < 100 or page >= 10:
                return out
            page += 1


def newest_runs(runs, rev):
    """Each floor workflow's newest run for the push of rev to main"""
    out = {}
    for path in FLOOR:
        mine = [r for r in runs if r.get("path") == path and of_main(r, rev)]
        if mine:
            out[path] = max(mine, key=lambda r: (r.get("run_number", 0), r.get("run_attempt", 0)))
    return out


def facts(gh, rev):
    repo = f"repos/{REPO}"
    branch = gh.get(f"{repo}/branches/main")
    head = branch["commit"]["sha"]
    runs = gh.listed(f"{repo}/actions/runs?head_sha={rev}&event=push&branch=main", "workflow_runs")
    # every attempt's jobs of each newest run, as GitHub records them: an
    # earlier attempt's failures count unless GitHub gave them no machine
    jobs = {}
    for r in newest_runs(runs, rev).values():
        for a in range(1, (r.get("run_attempt") or 1) + 1):
            jobs[(r["id"], a)] = gh.listed(f"{repo}/actions/runs/{r['id']}/attempts/{a}/jobs", "jobs")
    return {
        "branch": branch,
        "tags": gh.get(f"{repo}/git/matching-refs/tags/main"),
        "compared": gh.get(f"{repo}/compare/{rev}...{head}?per_page=1"),
        "runs": runs,
        # every check run, every attempt's: never only the latest of a name
        "check_runs": gh.listed(f"{repo}/commits/{rev}/check-runs?filter=all", "check_runs"),
        "jobs": jobs,
    }


def required(branch):
    """The checks main's protection names; none refuses"""
    rsc = (branch.get("protection") or {}).get("required_status_checks") or {}
    names = set(rsc.get("contexts") or []) | {c["context"] for c in rsc.get("checks") or []}
    if not branch.get("protected") or not names:
        raise Refused("main's protection requires no check: the gate has nothing of GitHub's to hold to")
    return names


def of_main(run, rev):
    """A run for the push of this commit to main in this repository: never a
    pull request's, a fork's, another branch's or a dispatch, whose workflow
    files someone could choose"""
    return (
        run.get("head_sha") == rev
        and run.get("event") == "push"
        and run.get("head_branch") == "main"
        and (run.get("head_repository") or {}).get("full_name") == REPO
        and (run.get("repository") or {}).get("full_name", REPO) == REPO
    )


def judge(f, rev):
    """None when rev passed; else why not"""
    if any(t.get("ref") == "refs/tags/main" for t in f["tags"]):
        return "a tag named main exists: main is ambiguous"
    if f["compared"].get("status") not in ("identical", "ahead"):
        return f"{rev} is not on main ({f['compared'].get('status')})"
    # queue-tested is set on a pull request's head before the queue merges
    # it, never on main's own commits; what main's pushes ran is the floor's
    # gate jobs (docs/design/ci.md, How a merge is allowed)
    names = (required(f["branch"]) - QUEUE_CHECKS) | FLOOR_CHECKS
    suites, wrong, set_aside = set(), [], set()
    newest_of = newest_runs(f["runs"], rev)
    for path in FLOOR:
        name = path.rsplit("/", 1)[-1]
        newest = newest_of.get(path)
        if newest is None:
            wrong.append(f"{name}: no run")
            continue
        if newest.get("status") != "completed":
            wrong.append(f"{name}: {newest.get('status')}")
        elif newest.get("conclusion") != "success":
            wrong.append(f"{name}: {newest.get('conclusion')}")
        suites.add(newest.get("check_suite_id"))
        # every attempt of the run: the newest clean, an earlier one only
        # clean or given no machine (classify); its jobs' own
        # failed checks are then set aside, and nothing else is
        last = newest.get("run_attempt") or 1
        for a in range(1, last + 1):
            jobs = (f.get("jobs") or {}).get((newest.get("id"), a))
            if jobs is None:
                wrong.append(f"{name}: attempt {a}'s jobs not read")
                continue
            said, _ = classify(jobs, GATE_OF[path])
            if said == "unread":
                wrong.append(f"{name}: attempt {a}'s jobs not read")
            elif a == last and said != "clean":
                wrong.append(f"{name}: attempt {a} is not green")
            elif a < last and said == "failed":
                wrong.append(f"{name}: attempt {a} failed, and not for want of a machine")
            elif a < last and said == "no machine":
                set_aside.update(j.get("id") for j in jobs)
    for name in sorted(names):
        ran = [c for c in f["check_runs"] if c.get("name") == name and c.get("head_sha") == rev
               and (c.get("check_suite") or {}).get("id") in suites and c.get("id") not in set_aside]
        if not ran:
            wrong.append(f"{name}: no run")
        for c in ran:
            if c.get("status") != "completed":
                wrong.append(f"{name}: {c.get('status')}")
            elif c.get("conclusion") != "success":
                wrong.append(f"{name}: {c.get('conclusion')}")
    if wrong:
        return f"GitHub has not passed {rev}: {', '.join(wrong)}"
    return None


def check(gh, rev):
    if not FULL.match(rev or ""):
        raise Refused(f"{rev!r} is not a full commit id")
    return judge(facts(gh, rev), rev)


def newest(gh, depth):
    """The newest of main's last `depth` first-parent commits that passed"""
    commits = gh.get(f"repos/{REPO}/commits?sha=main&per_page={depth}")
    for c in commits:
        why = check(gh, c["sha"])
        if why is None:
            return c["sha"]
        print(f"skip {c['sha'][:12]}: {why}", file=sys.stderr)
    return None


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="mode", required=True)
    c = sub.add_parser("check")
    c.add_argument("rev")
    n = sub.add_parser("newest")
    n.add_argument("--depth", type=int, default=20)
    args = p.parse_args()
    gh = GitHub(token())
    if args.mode == "check":
        why = check(gh, args.rev)
        if why:
            print(why, file=sys.stderr)
            sys.exit(1)
        print(f"{args.rev}: every required check passed on its push to main")
    else:
        rev = newest(gh, args.depth)
        if rev:
            print(rev)


if __name__ == "__main__":
    try:
        main()
    except Refused as e:
        print(f"gate: {e}", file=sys.stderr)
        sys.exit(1)
