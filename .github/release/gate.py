#!/usr/bin/env python3
"""The release gate (docs/design/repository-ci.md, Continuous delivery): a commit
is released or deployed only when it is on main, the merge queue made it, and
GitHub ran every required check in the queue's run of it, and every one passed
(main runs no CI: the queue tested the tree main became). Pending, failed,
cancelled, skipped where it must run, missing, or a commit the queue did not
make (an admin merge) all refuse.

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
         ".github/workflows/storage.yml", ".github/workflows/vm.yml"]
# their gate jobs, which must have passed in those runs whatever the protection
# names: main's protection now requires only the merge queue's check
QUEUE_CHECKS = {"queue-tested"}
FLOOR_CHECKS = {"app-required", "os-required", "proofs-required", "cargo-deny", "storage-required", "vm-required"}
# each floor workflow's gate job, which reports its jobs' results
GATE_OF = dict(zip(FLOOR, ["app-required", "os-required", "proofs-required", "cargo-deny", "storage-required",
                           "vm-required"]))
# jobs with continue-on-error: their failure does not fail their run, and
# GitHub's job data does not say so, so it is said here (by job id; a matrix
# job's name is "<id> (<values>)"); the merge queue reads it from here too.
# .github/tests/test_workflows.py holds this to every job-level
# continue-on-error in .github/workflows, and checks.rs to the same
ADVISORY = {"vm.yml": ["vm-windows"]}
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
# job data does not say which those are: ADVISORY names them, and they are
# left out before an attempt is classified (advisory()); every other failure
# counts.
GREEN = ("success", "skipped", "neutral")


def advisory(wf, job):
    """A job whose failure does not fail its run (ADVISORY)"""
    name = job.get("name") or ""
    return any(name == a or name.startswith(f"{a} (") for a in ADVISORY.get(wf, []))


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


# Main runs no CI (docs/design/ci.md): a commit's tests are the merge
# queue's run of it, and a queue run tests only what differs from the main it
# was built on. So the gate proves a chain: from the commit to be released,
# back along main's first parents, every merge must be one the queue made
# (bound below) whose run passed, until a commit with a full run: every floor
# workflow dispatched by hand on main at that very commit with no base, all
# required checks passed, nothing left out. An admin merge on the way (or any
# commit the queue did not make) breaks the chain, and only a full run of the
# released commit itself closes it. A queue merge is bound to its queue
# commit: the merge's two parents are main before and the pull request's
# head, and the queue commit has the merge's tree, exactly those two parents,
# and names them (Queue-Base, Queue-Head, full commit ids) and its branch
# (Queue-PR). Each floor run of it must be GitHub Actions' own dispatch on
# queue/<Queue-PR>, titled exactly "<workflow> queue/base <Queue-Base>". What
# a same-repository branch can still do is in docs/design/ci.md, Tokens and
# threat model.
QUEUE_BOT = "github-actions[bot]"
# first parents walked back to a fully tested commit, at most
CHAIN = 100
# jobs that must have run where a run is the whole proof (a full run); in a
# queue run they may be skipped as not needed, the changes job having passed
# "<id> (*)": a matrix job, at least one of whose jobs ran, and every one passed
MUST_RUN = {".github/workflows/storage.yml": ["tests"], ".github/workflows/vm.yml": ["vm (*)"]}
# vm.yml's job that a queue run has when it tested the changed part alone
# (.github/changes.py, PARTS): such a merge proves nothing for a release, only
# a complete run does
PART_ONLY = "part-only"


def is_job(name, job):
    """Whether a check run's name is the MUST_RUN job's (a matrix's: any of its jobs)"""
    if job.endswith(" (*)"):
        return name.startswith(job[:-2]) and name.endswith(")")
    return name == job or name.startswith(job + " (") and name.endswith(")")


def said(message):
    out = {}
    for line in (message or "").splitlines():
        if line.startswith("Queue-") and ": " in line:
            k, v = line.split(": ", 1)
            out[k] = v.strip()
    return out


def name_of(path):
    return path.rsplit("/", 1)[-1].removesuffix(".yml")


def bound(merge, queue):
    """Whether the queue commit is the one the queue merged as this commit"""
    m = said(queue.get("message"))
    parents = merge.get("parents") or []
    return (len(parents) == 2 and all(FULL.match(p or "") for p in parents)
            and queue.get("tree") == merge.get("tree") and queue.get("parents") == parents
            and m.get("Queue-Base") == parents[0] and m.get("Queue-Head") == parents[1]
            and (m.get("Queue-PR") or "").isdigit())


def of_queue(run, queue):
    """The queue's run of its commit: GitHub Actions' own dispatch on
    queue/<Queue-PR> of exactly that commit, titled with its base, in this
    repository; never a push, a pull request's, a fork's or anybody's
    dispatch by hand"""
    m = said(queue.get("message"))
    base = m.get("Queue-Base") or ""
    return (
        FULL.match(base) is not None
        and run.get("head_sha") == queue.get("sha")
        and run.get("event") == "workflow_dispatch"
        and run.get("head_branch") == f"queue/{m.get('Queue-PR')}"
        and (run.get("triggering_actor") or {}).get("login") == QUEUE_BOT
        and run.get("display_title") == f"{name_of(run.get('path') or '')} queue/base {base}"
        and (run.get("head_repository") or {}).get("full_name") == REPO
        and (run.get("repository") or {}).get("full_name", REPO) == REPO
    )


def of_full(run, commit):
    """A full run of a commit: dispatched on main at exactly that commit with
    no base (titled by its workflow alone), in this repository"""
    return (
        run.get("head_sha") == commit
        and run.get("event") == "workflow_dispatch"
        and run.get("head_branch") == "main"
        and run.get("display_title") == name_of(run.get("path") or "")
        and (run.get("head_repository") or {}).get("full_name") == REPO
        and (run.get("repository") or {}).get("full_name", REPO) == REPO
    )


def newest_runs(runs, counts):
    """Each floor workflow's newest run of those that count"""
    out = {}
    for path in FLOOR:
        mine = [r for r in runs if r.get("path") == path and counts(r)]
        if mine:
            out[path] = max(mine, key=lambda r: (r.get("run_number", 0), r.get("run_attempt", 0)))
    return out


# A queue run leaves out what an earlier queue run passed on the same input
# (.github/passed.py). A job left out so says which run did it, in a step
# "reused <run> <job>: <key>" of the `passed` job or of its own (vm). The gate
# follows each to that run: nothing is counted as tested for being skipped
REUSED = re.compile(r"^reused ([0-9]+) ([^:]+): (vm \S+|[0-9a-f]{40})$")
# the jobs one `passed` output stands for, where not the one of its name
FAMILIES = {"platforms": ["platforms", "platforms-lint"], "boxes": ["boxes"], "cargo_nix": ["cargo-nix"],
            "rust_checks": ["rust-checks"], "ci_windows": ["ci-windows"]}


def markers(jobs):
    """[(run, job, key)] of the steps that say a pass was taken from an
    earlier run; (None, ...) for one that cannot be read"""
    out = []
    for j in jobs:
        name = j.get("name") or ""
        if name != "passed" and not name.startswith("vm ("):
            continue
        for s in j.get("steps") or []:
            if (s.get("name") or "").startswith("reused ") and s.get("conclusion") != "skipped":
                m = REUSED.match(s["name"])
                ok = m is not None and s.get("conclusion") == "success"
                out.append((int(m.group(1)), m.group(2), m.group(3)) if ok else (None, name, s["name"]))
    return out


def stands(source, path, ci, job, key):
    """Why the run `source` does not prove `job` on `key` for a run of the
    workflow `path`; None when it does"""
    run, queue = source.get("run") or {}, source.get("queue") or {}
    if run.get("path") != path or not of_queue(run, queue):
        return "not a queue run of this workflow"
    if not source.get("github") or source["github"] not in ci:
        return "its .github was neither this run's nor the base's"
    for member in FAMILIES.get(job, [job]):
        legs, total = set(), 0
        for j in source.get("jobs") or []:
            name = j.get("name") or ""
            if name != member and (member.startswith("vm (") or not name.startswith(member + " (")):
                continue
            for s in j.get("steps") or []:
                m = re.match(r"^key (vm \S+|[0-9a-f]{40})(?: of ([0-9]+))?$", s.get("name") or "")
                if m and m.group(1) == key and s.get("conclusion") == "success":
                    if j.get("conclusion") in ("failure", "timed_out"):
                        return f"{name} failed on this very input"
                    if j.get("conclusion") == "success":
                        legs.add(name)
                        total = max(total, int(m.group(2) or 1))
        if not legs or len(legs) != total:
            return f"{member} did not pass it whole there"
    return None


def reused_wrong(c, newest_of, strict):
    """What is wrong with the passes a candidate's newest runs took over"""
    wrong = []
    for path, newest in newest_of.items():
        jobs = [j for (run, _), js in (c.get("jobs") or {}).items() if run == newest.get("id") for j in js]
        for run, job, key in markers(jobs):
            where = f"{name_of(path)}.yml {job}"
            if run is None:
                wrong.append(f"{where}: an earlier pass it cannot name")
            elif strict:
                wrong.append(f"{where}: a full run leaves out nothing")
            else:
                source = (c.get("sources") or {}).get(run)
                why = "not read" if source is None else stands(source, path, c.get("ci") or [], job, key)
                if why is not None:
                    wrong.append(f"{where}: taken from run {run}, {why}")
    return wrong


def dot_github(gh, repo, commit):
    """The tree of .github at a commit"""
    tree = gh.get(f"{repo}/git/commits/{commit}")["tree"]["sha"]
    return next((e["sha"] for e in gh.get(f"{repo}/git/trees/{tree}")["tree"] if e.get("path") == ".github"), None)


def reused_facts(gh, repo, queue, found):
    """The runs a queue commit's runs took passes from, and the two .github
    trees they may have had: the queue commit's and its base's"""
    named = {run for js in found["jobs"].values() for run, _, _ in markers(js) if run is not None}
    if not named:
        return {}
    sources = {}
    for run_id in named:
        run = gh.get(f"{repo}/actions/runs/{run_id}")
        q = gh.get(f"{repo}/git/commits/{run['head_sha']}")
        jobs = []
        for a in range(1, (run.get("run_attempt") or 1) + 1):
            jobs += gh.listed(f"{repo}/actions/runs/{run_id}/attempts/{a}/jobs", "jobs")
        sources[run_id] = {"run": run, "github": dot_github(gh, repo, run["head_sha"]), "jobs": jobs,
                           "queue": {"sha": run["head_sha"], "message": q.get("message", "")}}
    ci = [dot_github(gh, repo, sha) for sha in (queue["sha"], queue["parents"][0])]
    return {"sources": sources, "ci": [t for t in ci if t]}


def runs_facts(gh, repo, sha, counts):
    """A commit's runs, every attempt's jobs of each newest one, and every
    check run (filter=all: never only the latest of a name)"""
    runs = gh.listed(f"{repo}/actions/runs?head_sha={sha}&event=workflow_dispatch", "workflow_runs")
    jobs = {}
    for r in newest_runs(runs, counts).values():
        for a in range(1, (r.get("run_attempt") or 1) + 1):
            jobs[(r["id"], a)] = gh.listed(f"{repo}/actions/runs/{r['id']}/attempts/{a}/jobs", "jobs")
    return {"runs": runs, "jobs": jobs,
            "check_runs": gh.listed(f"{repo}/commits/{sha}/check-runs?filter=all", "check_runs")}


def link_facts(gh, repo, rev):
    """What GitHub says of one commit of the chain: its merge, the queue's
    commits of its tree and their runs, and any full run of it"""
    c = gh.get(f"{repo}/git/commits/{rev}")
    merge = {"sha": rev, "tree": c["tree"]["sha"], "parents": [p["sha"] for p in c.get("parents") or []]}
    # the queue's commits of this very tree, from each floor workflow's last
    # hundred dispatches before the merge (its run comes just before it merges)
    at = c["committer"]["date"]
    shas = []
    for path in FLOOR:
        for r in gh.get(f"{repo}/actions/workflows/{name_of(path)}.yml/runs?event=workflow_dispatch&created=%3C%3D{at}&per_page=100")["workflow_runs"]:
            if (r.get("head_commit") or {}).get("tree_id") == merge["tree"] and r.get("head_sha") not in shas:
                shas.append(r["head_sha"])
    candidates = []
    for sha in shas:
        q = gh.get(f"{repo}/git/commits/{sha}")
        queue = {"sha": sha, "tree": q["tree"]["sha"], "parents": [p["sha"] for p in q.get("parents") or []],
                 "message": q.get("message", "")}
        if bound(merge, queue):
            found = runs_facts(gh, repo, sha, lambda r, q=queue: of_queue(r, q))
            candidates.append({"queue": queue, **found, **reused_facts(gh, repo, queue, found)})
    return {"merge": merge, "candidates": candidates,
            "full": runs_facts(gh, repo, rev, lambda r: of_full(r, rev))}


def facts(gh, rev):
    repo = f"repos/{REPO}"
    branch = gh.get(f"{repo}/branches/main")
    head = branch["commit"]["sha"]
    out = {
        "branch": branch,
        "tags": gh.get(f"{repo}/git/matching-refs/tags/main"),
        "compared": gh.get(f"{repo}/compare/{rev}...{head}?per_page=1"),
    }
    names = (required(branch) - QUEUE_CHECKS) | FLOOR_CHECKS
    # the chain, read as far as it holds: each commit's facts, its parent's
    # under "before" while its own merge is a queue merge that passed and it
    # has no full run
    node, sha = out, rev
    for _ in range(CHAIN):
        node.update(link_facts(gh, repo, sha))
        if judge_runs(node["full"], names, lambda r, s=sha: of_full(r, s), sha, strict=True) is None:
            break
        if judge_link(node, names) is not None:
            break
        node["before"] = {}
        node, sha = node["before"], node["merge"]["parents"][0]
    return out


def required(branch):
    """The checks main's protection names; none refuses"""
    rsc = (branch.get("protection") or {}).get("required_status_checks") or {}
    names = set(rsc.get("contexts") or []) | {c["context"] for c in rsc.get("checks") or []}
    if not branch.get("protected") or not names:
        raise Refused("main's protection requires no check: the gate has nothing of GitHub's to hold to")
    return names


def full_run_needed(rev):
    return (f"Only a full run of {rev} itself closes the chain: with main at {rev}, start each floor workflow "
            f"by hand with no base, then ask the gate again:\n"
            f"  for w in {' '.join(name_of(p) for p in FLOOR)}; do gh workflow run $w.yml --ref main; done\n"
            f"(the chain is walked at most {CHAIN} first parents back: about every {CHAIN} merges a full run is needed "
            f"anyway)")


def judge(f, rev):
    """None when rev passed; else why not"""
    if any(t.get("ref") == "refs/tags/main" for t in f["tags"]):
        return "a tag named main exists: main is ambiguous"
    if f["compared"].get("status") not in ("identical", "ahead"):
        return f"{rev} is not on main ({f['compared'].get('status')})"
    # queue-tested is set on a pull request's head before the queue merges
    # it; what the runs ran is the floor's gate jobs (docs/design/ci.md, How
    # a merge is allowed)
    names = (required(f["branch"]) - QUEUE_CHECKS) | FLOOR_CHECKS
    node, parent = f, None
    for _ in range(CHAIN):
        sha = (node.get("merge") or {}).get("sha")
        # each link is the first parent of the one before it
        if parent is not None and sha != parent:
            return f"{rev} is not proven: the chain read is not main's first parents"
        full = node.get("full")
        full_why = None
        if full is not None:
            full_why = judge_runs(full, names, lambda r, s=sha: of_full(r, s), sha, strict=True)
            if full_why is None:
                return None
            if not newest_runs(full.get("runs") or [], lambda r, s=sha: of_full(r, s)):
                full_why = None
        why = judge_link(node, names)
        if why is not None:
            if full_why is not None:
                why += f"; its full run: {full_why}"
            return (f"{rev} is not proven: the chain back to a fully tested commit breaks at {sha}: {why}. "
                    + full_run_needed(rev))
        parent = node["merge"]["parents"][0]
        node = node.get("before")
        if not node:
            return f"{rev} is not proven: no fully tested commit on its first parents. " + full_run_needed(rev)
    return f"{rev} is not proven: no fully tested commit within {CHAIN} first parents. " + full_run_needed(rev)


def judge_link(node, names):
    """None when the node's commit is a queue merge whose run passed"""
    merge = node.get("merge") or {}
    if len(merge.get("parents") or []) != 2:
        return "not a merge the queue made"
    found = [c for c in node.get("candidates") or [] if bound(merge, c.get("queue") or {})]
    if not found:
        return "not a merge the queue made (no queue commit of its tree and both its parents)"
    if any(j.get("name") == PART_ONLY and j.get("conclusion") == "success"
           for c in found for jobs in (c.get("jobs") or {}).values() for j in jobs):
        return "its queue run tested the changed part alone"
    whys = []
    for c in found:
        why = judge_runs(c, names, lambda r, q=c["queue"]: of_queue(r, q), c["queue"]["sha"], strict=False)
        if why is None:
            return None
        whys.append(why)
    return "; ".join(whys)


def judge_runs(c, names, counts, rev, strict):
    """None when the runs that count passed whole; strict (a full run): the
    jobs of MUST_RUN ran; else a skipped one counts only beside a changes
    job that passed"""
    suites, wrong, set_aside = {}, [], set()
    newest_of = newest_runs(c.get("runs") or [], counts)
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
        suites[path] = newest.get("check_suite_id")
        # every attempt of the run: the newest clean, an earlier one only
        # clean or given no machine (classify); its jobs' own
        # failed checks are then set aside, and nothing else is
        last = newest.get("run_attempt") or 1
        for a in range(1, last + 1):
            jobs = (c.get("jobs") or {}).get((newest.get("id"), a))
            if jobs is None:
                wrong.append(f"{name}: attempt {a}'s jobs not read")
                continue
            kind, _ = classify([j for j in jobs if not advisory(name, j)], GATE_OF[path])
            if kind == "unread":
                wrong.append(f"{name}: attempt {a}'s jobs not read")
            elif a == last and kind != "clean":
                wrong.append(f"{name}: attempt {a} is not green")
            elif a < last and kind == "failed":
                wrong.append(f"{name}: attempt {a} failed, and not for want of a machine")
            elif a < last and kind == "no machine":
                set_aside.update(j.get("id") for j in jobs)
    wrong += reused_wrong(c, newest_of, strict)
    checks = [k for k in c.get("check_runs") or [] if k.get("head_sha") == rev and k.get("id") not in set_aside]
    for path, must in MUST_RUN.items():
        suite = suites.get(path)
        if suite is None:
            continue
        mine = [k for k in checks if (k.get("check_suite") or {}).get("id") == suite]
        changed = any(k.get("name") == "changes" and k.get("conclusion") == "success" for k in mine)
        for job in must:
            ran = [k for k in mine if is_job(k.get("name") or "", job)]
            # a matrix GitHub skipped whole may leave no job at all: right
            # only where a skip is (a queue run, its changes job passed)
            if not ran and not (job.endswith(" (*)") and not strict and changed):
                wrong.append(f"{name_of(path)}.yml {job}: no run")
            for k in ran:
                if k.get("conclusion") == "success":
                    continue
                # a queue run leaves out what its change does not need, its
                # changes job having said so; a full run leaves out nothing
                if k.get("conclusion") == "skipped" and not strict and changed:
                    continue
                wrong.append(f"{name_of(path)}.yml {job}: {k.get('conclusion') or k.get('status')}")
    for name in sorted(names):
        ran = [k for k in checks if k.get("name") == name and (k.get("check_suite") or {}).get("id") in suites.values()]
        if not ran:
            wrong.append(f"{name}: no run")
        for k in ran:
            if k.get("status") != "completed":
                wrong.append(f"{name}: {k.get('status')}")
            elif k.get("conclusion") != "success":
                wrong.append(f"{name}: {k.get('conclusion')}")
    if wrong:
        return f"the runs of {rev}: {', '.join(wrong)}"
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
