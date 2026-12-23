#!/usr/bin/env python3
# The merge queue (docs/design/ci.md, Merge queue). Pull requests labelled
# `queue` are tested together on throwaway branches queue/<n>: main+A, then
# main+A+B, ... and merged into main in order once their combination passed
# every gate. Nothing lands unless GitHub's merge is exactly the tree tested.
#   queue.py run      the driver, until the queue is empty (queue.yml)
#   queue.py once     one pass, for the tests (tests/ci/queue.sh)
#   queue.py status   the queue as it stands, changing nothing
# Everything it knows is on GitHub: the labels, the queue/* branches (each
# commit says what it holds) and the runs on them, so any pass may be the
# first.
import base64
import json
import os
import subprocess
import sys
import time
import urllib.error
import urllib.request

# the rule the release gates use too, kept in gate.py: it runs alone elsewhere
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "release"))
from gate import classify, unstarted  # noqa: E402

REPO = os.environ.get("GITHUB_REPOSITORY", "David-Bascom05/Commonty")
OWNER, NAME = REPO.split("/")
BASE = os.environ.get("QUEUE_BASE", "main")
# one pull request gets runs at a time (David, 2026-12-22): the next is
# built and tested once the one in front merged or was taken out
DEPTH = int(os.environ.get("QUEUE_DEPTH", "1"))
POLL = int(os.environ.get("QUEUE_POLL", "90"))
# a job GitHub never gave a machine (no runner, no step run: "not acquired by
# Runner ... capacity constraints") is no result: its run's failed jobs are
# asked for again, the n-th time NO_MACHINE_WAIT * n seconds after the last
# attempt ended, at most NO_MACHINE_TRIES attempts in all. At once: GitHub
# itself waits 15 minutes before it gives up on a job, and a gap only loses
# our place in line (2026-12-22: of 20 jobs asked for again, 5 of 5 asked
# within 2.3 minutes got a machine, 10 of 15 asked 4 to 33 minutes later)
NO_MACHINE_WAIT = int(os.environ.get("QUEUE_NO_MACHINE_WAIT", "0"))
NO_MACHINE_TRIES = int(os.environ.get("QUEUE_NO_MACHINE_TRIES", "6"))
# a run cancelled and still not over after this long is force-cancelled
STOP_FORCE = int(os.environ.get("QUEUE_STOP_FORCE", "300"))
# a job lives six hours at most; the driver hands over to a new run before
HOURS = float(os.environ.get("QUEUE_HOURS", "5.5"))
# pushes and merges: a token that may change workflow files, when there is
# one (GitHub's own token may not); checks and dispatches: GitHub's own
# (stripped: a secret pasted with a newline is refused as a bad credential)
WRITER = (os.environ.get("QUEUE_TOKEN") or "").strip()
LABEL, FAILED, CHECK, RUNS = "queue", "queue-failed", "queue-tested", "queue-runs"
# who the queue's dispatches come from: GitHub's own token in queue.yml
QUEUE_ACTORS = {"github-actions[bot]"}
# each workflow that gates main, and its gate job
GATES = {"app.yml": "app-required", "os.yml": "os-required",
         "proofs.yml": "proofs-required", "deps.yml": "cargo-deny",
         "storage.yml": "storage-required", "vm.yml": "vm-required"}
# jobs with continue-on-error: their failure does not fail their run, and
# GitHub's job data does not say so, so it is said here (by job id; a matrix
# job's name is "<id> (<values>)"). .github/tests/test_workflows.py holds
# this to every job-level continue-on-error in .github/workflows
ADVISORY = {"vm.yml": ["vm-windows"]}
# the workflows whose run on main builds the caches queue runs read, and
# runs no test (main runs no CI, docs/design/ci.md)
CACHES = ("app.yml", "storage.yml", "proofs.yml")
ACTIONS_APP = "github-actions"
SERVER = os.environ.get("GITHUB_SERVER_URL", "https://github.com")


def workflow(run):
    return os.path.basename(run.get("path", "").split("@")[0])


class Fatal(Exception):
    pass


def log(*a):
    print(*a, file=sys.stderr, flush=True)


def sh(*args, ok=False, inp=None):
    # git never asks for a password: a refused token fails at once
    env = dict(os.environ, GIT_TERMINAL_PROMPT="0")
    r = subprocess.run(args, capture_output=True, text=True, input=inp, env=env)
    if r.returncode and not ok:
        # the command without its credentials
        shown = " ".join("AUTHORIZATION: (hidden)" if "AUTHORIZATION:" in a else a for a in args)
        raise Fatal(f"{shown}: {r.stderr.strip()}")
    return r if ok else r.stdout.strip()


def git(*args, ok=False):
    return sh("git", *args, ok=ok)


def api(path, method="GET", body=None, token=None, fields=()):
    cmd = ["gh", "api", "-X", method, path]
    for f in fields:
        cmd += ["-f", f]
    env = dict(os.environ)
    if token:
        env["GH_TOKEN"] = token
    r = subprocess.run(cmd + (["--input", "-"] if body is not None else []), capture_output=True,
                       text=True, env=env, input=json.dumps(body) if body is not None else None)
    if r.returncode:
        raise ApiError(f"{method} {path}: {(r.stdout + r.stderr).strip()}")
    return json.loads(r.stdout) if r.stdout.strip() else None


class ApiError(Exception):
    pass


QUEUED = """query($owner:String!,$name:String!){repository(owner:$owner,name:$name){
 pullRequests(states:OPEN,labels:["queue"],first:50){nodes{
  number title headRefName headRefOid isDraft baseRefName createdAt
  author{login} headRepository{nameWithOwner} labels(first:30){nodes{name}}
  timelineItems(itemTypes:[LABELED_EVENT],last:50){nodes{...on LabeledEvent{createdAt label{name}}}}}}}}"""


class PR:
    def __init__(self, n):
        self.number = n["number"]
        self.title = n["title"]
        self.ref = n["headRefName"]
        self.head = n["headRefOid"]
        self.draft = n["isDraft"]
        self.base = n["baseRefName"]
        self.author = (n.get("author") or {}).get("login", "")
        self.repo = (n.get("headRepository") or {}).get("nameWithOwner", "")
        self.labels = {x["name"] for x in n["labels"]["nodes"]}
        at = [e["createdAt"] for e in n["timelineItems"]["nodes"] if e and e["label"]["name"] == LABEL]
        self.queued_at = max(at) if at else n["createdAt"]

    def refusal(self):
        # only the owner's own branches: the queue pushes and merges with
        # write tokens, so a fork's code never gets near them
        if self.repo != REPO:
            return "it comes from a fork; the queue takes only this repository's own branches"
        if self.author != OWNER:
            return f"it was opened by {self.author}; the queue takes only pull requests opened by {OWNER}"
        if self.base != BASE:
            return f"it targets {self.base}; the queue merges into {BASE} only"
        if self.draft:
            return "it is a draft"
        return None


def queued():
    out = api("graphql", "POST", fields=[f"query={QUEUED}", f"owner={OWNER}", f"name={NAME}"])
    prs = [PR(n) for n in out["data"]["repository"]["pullRequests"]["nodes"]]
    return sorted(prs, key=lambda p: (p.queued_at, p.number))


def tree(rev):
    return git("rev-parse", f"{rev}^{{tree}}")


def parents(rev):
    return git("rev-list", "--parents", "-n1", rev).split()[1:]


# what a queue/<n> commit holds, from its message
def holds(sha):
    out = {}
    for line in git("log", "-1", "--format=%B", sha).splitlines():
        if line.startswith("Queue-") and ": " in line:
            k, v = line.split(": ", 1)
            out[k] = v
    return out


def commit(t, ps, msg):
    env = dict(os.environ, GIT_AUTHOR_NAME="queue", GIT_AUTHOR_EMAIL="queue@invalid",
               GIT_COMMITTER_NAME="queue", GIT_COMMITTER_EMAIL="queue@invalid")
    args = ["git", "commit-tree", t, "-F", "-"]
    for p in ps:
        args += ["-p", p]
    return subprocess.run(args, input=msg, capture_output=True, text=True, env=env, check=True).stdout.strip()


def auth_args():
    if not WRITER:
        tok = os.environ.get("GH_TOKEN", "")
    else:
        tok = WRITER
    if not tok:
        return []
    basic = base64.b64encode(f"x-access-token:{tok}".encode()).decode()
    return ["-c", f"http.{SERVER}/.extraheader=AUTHORIZATION: basic {basic}"]


def push(*refspecs):
    if not refspecs:
        return
    try:
        git(*auth_args(), "push", "--force", "--atomic", "origin", *refspecs)
    except Fatal as e:
        if WRITER and ("could not read Username" in str(e) or "Authentication failed" in str(e)
                       or "terminal prompts disabled" in str(e)):
            raise Fatal("GitHub refused QUEUE_TOKEN for a push (bad or expired credentials): "
                        "the owner renews the secret") from e
        raise


def fetch():
    git("fetch", "-q", "--prune", "origin", f"+refs/heads/{BASE}:refs/remotes/origin/{BASE}",
        "+refs/heads/queue/*:refs/remotes/origin/queue/*")


def remote_base():
    out = git("ls-remote", "origin", f"refs/heads/{BASE}")
    return out.split()[0]


def branches():
    out = git("for-each-ref", "--format=%(refname:lstrip=4) %(objectname)", "refs/remotes/origin/queue/")
    res = {}
    for line in out.splitlines():
        n, sha = line.split()
        if n.isdigit():
            res[int(n)] = sha
    return res


def parse_time(s):
    from datetime import datetime
    return datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp()


def advisory(wf, job):
    """A job whose failure does not fail its run (ADVISORY)"""
    name = job.get("name") or ""
    return any(name == a or name.startswith(f"{a} (") for a in ADVISORY.get(wf, []))


def broken(wf, job):
    """A job that ran and failed, and counts: what decides a combination"""
    return (job.get("conclusion") in ("failure", "timed_out") and not unstarted(job)
            and job.get("name") != GATES[wf] and not advisory(wf, job))


def run_url(run):
    return run.get("html_url") or f"{SERVER}/{REPO}/actions/runs/{run['id']}"


class Queue:
    def __init__(self, write=True):
        self.write = write
        self.final = {}       # sha -> (state, detail): pass and fail never change
        self.dispatched = {}  # (sha, workflow) -> time
        self.mine = {}        # sha -> workflow -> run ids this driver dispatched
        self.gone = set()     # pull requests taken out in this pass
        self.stopping = {}    # run id -> when this driver cancelled it

    def comment(self, pr, body):
        api(f"repos/{REPO}/issues/{pr.number}/comments", "POST", {"body": body})

    def unlabel(self, pr, label):
        try:
            api(f"repos/{REPO}/issues/{pr.number}/labels/{label}", "DELETE")
        except ApiError as e:
            if "404" not in str(e) and "Label does not exist" not in str(e):
                raise

    def eject(self, pr, why):
        log(f"#{pr.number} out of the queue: {why}")
        self.gone.add(pr.number)
        if not self.write:
            return
        self.unlabel(pr, LABEL)
        api(f"repos/{REPO}/issues/{pr.number}/labels", "POST", {"labels": [FAILED]})
        self.comment(pr, f"Taken out of the merge queue: {why}\n\nFix it and add the `{LABEL}` label again "
                         f"(docs/design/ci.md, Merge queue).")

    # A queued pull request is finished: nothing is pushed to it while it
    # waits or runs (David, 2026-12-22). A push takes it out; its queue
    # branch goes (step: stale), which cancels its runs, and only a person
    # queues it again
    def moved(self, pr, old):
        self.eject(pr, f"the head moved from {old[:12]} to {pr.head[:12]} while it was queued, so it was not "
                       f"finished. Nothing is pushed to a queued pull request; nothing of {pr.head[:12]} was "
                       f"tested or merged")

    # The head when `queue` was last added: the last push to the branch at
    # or before that moment, from the repository's activity (pushes and
    # force pushes, with their times). None when GitHub has no push of the
    # branch that old: then the head the first pass saw stands for it
    def head_at_label(self, pr):
        try:
            acts = api(f"repos/{REPO}/activity?ref=refs/heads/{pr.ref}&direction=desc&per_page=100")
        except ApiError as e:
            log(f"#{pr.number}: activity not read ({e})")
            return None
        before = [a for a in acts or [] if a.get("timestamp", "") <= pr.queued_at and a.get("after")
                  and a.get("activity_type") in ("push", "force_push", "branch_creation")]
        return max(before, key=lambda a: a["timestamp"])["after"] if before else None

    # A run of this workflow the queue's identity dispatched on this ref and
    # commit, with this base, that has not finished. It is never adopted
    # (only a run GitHub's dispatch answer names is the queue's), but nothing
    # is dispatched over it: on a queue branch a second dispatch cancels it
    # (the gated workflows' concurrency), on main it doubles the work
    def going(self, sha, ref, base):
        out = api(f"repos/{REPO}/actions/runs?head_sha={sha}&event=workflow_dispatch&per_page=100")["workflow_runs"]
        return {workflow(r) for r in out if r.get("status") != "completed" and r.get("head_branch") == ref
                and (r.get("triggering_actor") or {}).get("login") in QUEUE_ACTORS
                and (r.get("display_title") or "").endswith(f"queue/base {base}")}

    def dispatch(self, sha, ref, base, wfs=GATES):
        ids = {}
        going = self.going(sha, ref, base)
        for wf in wfs:
            if wf in going:
                # looked at again once it is over (result, lost)
                log(f"{wf} on {ref} ({sha[:12]}) is already queued or running; not dispatched again")
                self.dispatched[(sha, wf)] = time.time()
                continue
            log(f"dispatch {wf} on {ref} ({sha[:12]}, base {base[:12]})")
            out = api(f"repos/{REPO}/actions/workflows/{wf}/dispatches", "POST",
                      {"ref": ref, "inputs": {"base": base}, "return_run_details": True})
            self.dispatched[(sha, wf)] = time.time()
            # the run is the one GitHub names for this dispatch, never one
            # found on the branch afterwards (someone else's could be there)
            if not (out or {}).get("workflow_run_id"):
                raise Fatal(f"dispatching {wf} on {ref} named no run; nothing is judged without its id")
            ids[wf] = out["workflow_run_id"]
        return ids

    # The runs a combination is judged by are the ones this driver
    # dispatched (self.mine). For a later driver their ids are also written
    # in a queue-runs check on the commit, which is only a hint: any
    # workflow allowed to write checks could write one, so every run is
    # checked against GitHub itself before it counts (genuine), and a failed
    # genuine run counts whether the hint names it or not (result)
    def record(self, sha, n, wfs):
        base = holds(sha)["Queue-Base"]
        ids = self.dispatch(sha, f"queue/{n}", base, wfs)
        if not ids:
            return
        mine = self.mine.setdefault(sha, {})
        for wf, i in ids.items():
            mine.setdefault(wf, set()).add(i)
        runs = {wf: sorted(v) for wf, v in mine.items()}
        api(f"repos/{REPO}/check-runs", "POST", {
            "name": RUNS, "head_sha": sha, "status": "completed", "conclusion": "neutral",
            "output": {"title": f"the queue's runs, base {base[:12]}",
                       "summary": json.dumps({"base": base, "runs": runs})}})

    def runs(self, sha, n):
        out = api(f"repos/{REPO}/actions/runs?head_sha={sha}&event=workflow_dispatch&per_page=100")["workflow_runs"]
        return [r for r in out if r.get("head_branch") == f"queue/{n}"]

    def checks(self, sha):
        return api(f"repos/{REPO}/commits/{sha}/check-runs?per_page=100")["check_runs"]

    def hinted(self, checks):
        out = {}
        for c in checks:
            if c["name"] != RUNS or (c.get("app") or {}).get("slug") != ACTIONS_APP:
                continue
            try:
                for wf, ids in json.loads(c["output"]["summary"])["runs"].items():
                    out.setdefault(wf, set()).update(int(i) for i in (ids if isinstance(ids, list) else [ids]))
            except (KeyError, TypeError, ValueError, AttributeError):
                continue
        return out

    # A run counts for a combination only if GitHub says it is that
    # workflow, dispatched by the queue's own identity on that branch and
    # commit, with the commit's base (its run name, run-name in the
    # workflow), from this repository
    def genuine(self, r, wf, sha, n, base):
        return (workflow(r) == wf and r.get("head_sha") == sha and r.get("head_branch") == f"queue/{n}"
                and r.get("event") == "workflow_dispatch"
                and (r.get("triggering_actor") or {}).get("login") in QUEUE_ACTORS
                and (r.get("display_title") or "").endswith(f"queue/base {base}")
                and (r.get("repository") or {}).get("id") == (r.get("head_repository") or {}).get("id"))

    # the jobs of one attempt of a run, the latest unless said
    def jobs(self, r, attempt=None):
        attempt = attempt or r.get("run_attempt") or 1
        return api(f"repos/{REPO}/actions/runs/{r['id']}/attempts/{attempt}/jobs?per_page=100")["jobs"]

    # The jobs of a run's latest attempt that GitHub never gave a machine,
    # when they are its only failures (with the gate job, which only reports
    # them); None when any job that got a runner failed, was cancelled or
    # timed out: that is a result, never asked for again
    def no_machine(self, r, wf, jobs=None):
        jobs = self.jobs(r) if jobs is None else jobs
        jobs = [j for j in jobs if not advisory(wf, j)]
        # the rule the release gates use too (.github/release/gate.py)
        said, lost = classify(jobs, GATES[wf])
        return lost if said == "no machine" else None

    # Whether an earlier attempt of a run had a job that ran and failed: a
    # pass after it is a retry, whoever asked for it
    def failed_before(self, r, wf):
        for attempt in range(1, r.get("run_attempt") or 1):
            jobs = self.jobs(r, attempt)
            if any(broken(wf, j) for j in jobs):
                return True
        return False

    # what failed, for the comment: the job, its failed step, its link, the
    # other jobs failed by then, and the runs the queue stops (not failures)
    def why_failed(self, broke, latest, jobs):
        wf, r, j = broke[0]
        step = next((x.get("name") for x in j.get("steps") or [] if x.get("conclusion") in ("failure", "timed_out")), None)
        out = (f"{j.get('name')} in {wf} {j.get('conclusion')}" + (f' at step "{step}"' if step else "")
               + f": {j.get('html_url') or run_url(r)}")
        if len(broke) > 1:
            out += "; also failed by then: " + ", ".join(f"{b[2].get('name')} in {b[0]} ({b[2].get('html_url') or run_url(b[1])})"
                                                         for b in broke[1:])
        going = [(w, x) for w, x in latest.items() if x["status"] != "completed"]
        if going:
            out += ("\n\nStopped by the queue at once, not failed: " +
                    ", ".join(f"{w} ({run_url(x)}: {', '.join(k.get('name') for k in jobs.get(w, []) if k.get('conclusion') is None) or 'its jobs'})"
                              for w, x in going))
        return out


    # pass, fail (with the run that failed), nomachine or pending, for one
    # combination
    def result(self, sha, n):
        if sha in self.final:
            return self.final[sha]
        base = holds(sha)["Queue-Base"]
        checks = self.checks(sha)
        ids = self.hinted(checks)
        for wf, v in self.mine.get(sha, {}).items():
            ids.setdefault(wf, set()).update(v)
        listed = self.runs(sha, n)
        by_id = {r["id"]: r for r in listed}
        latest = {}
        for wf in GATES:
            ok = [by_id[i] for i in ids.get(wf, ()) if i in by_id and self.genuine(by_id[i], wf, sha, n, base)]
            if ok:
                latest[wf] = max(ok, key=lambda r: r["id"])
        # a job that got a machine and failed or timed out decides at once,
        # whether its run is over or not (app.yml's stop job cancels its own
        # run once a job fails): the combination failed, and its other runs are
        # stopped rather than left to use machines. A job
        # GitHub never gave a machine is no failure (asked for again below),
        # the gate job only reports, a job left out or skipped ran nothing,
        # and a job the queue cancelled is no result.
        # The queue-runs record only names which passing runs count: any
        # workflow allowed to write checks can write or rewrite one, and one
        # allowed to start runs can start the same gates again. So a failure
        # of any such run on this combination decides, named or not: a later
        # pass never hides it
        every = [(wf, r) for wf in GATES for r in by_id.values() if self.genuine(r, wf, sha, n, base)]
        seen = {r["id"]: self.jobs(r) for _, r in every if r.get("conclusion") != "success"}
        jobs = {wf: seen[r["id"]] for wf, r in latest.items() if r["id"] in seen}
        broke = [(wf, r, j) for wf, r in every for j in seen.get(r["id"], []) if broken(wf, j)]
        if broke:
            self.final[sha] = ("fail", self.why_failed(broke, latest, jobs))
            return self.final[sha]
        for wf, r in every:
            failed = (r["status"] == "completed" and r["conclusion"] not in ("success", "cancelled")
                      and self.no_machine(r, wf, seen[r["id"]]) is None)
            if failed or self.failed_before(r, wf):
                self.final[sha] = ("fail", f"{wf} {r['conclusion'] if failed else 'failed on an earlier attempt'}: {run_url(r)}")
                return self.final[sha]
        # a failure that ran decides (above); a job GitHub never gave a machine is
        # asked for again, at once, and after NO_MACHINE_TRIES attempts the
        # pull request goes out saying so
        lost = {}
        for wf, r in latest.items():
            if r["status"] == "completed" and r["conclusion"] not in ("success", "cancelled"):
                missed = self.no_machine(r, wf, jobs[wf])
                if missed is None:
                    self.final[sha] = ("fail", f"{wf} {r['conclusion']}: {run_url(r)}")
                    return self.final[sha]
                lost[wf] = missed
        for wf, jobs in lost.items():
            r = latest[wf]
            attempt = r.get("run_attempt") or 1
            if attempt >= NO_MACHINE_TRIES:
                self.final[sha] = ("nomachine", f"{wf}: GitHub gave no machine to {', '.join(jobs)} in "
                                                f"{attempt} attempts: {run_url(r)}")
                return self.final[sha]
        for wf, jobs in lost.items():
            r = latest[wf]
            attempt = r.get("run_attempt") or 1
            due = NO_MACHINE_WAIT * attempt
            ended = r.get("updated_at") or ""
            if self.write and ended and time.time() - parse_time(ended) >= due:
                log(f"{wf} {run_url(r)} attempt {attempt}: GitHub gave no machine to {', '.join(jobs)}; "
                    f"its failed jobs asked for again (attempt {attempt + 1} of at most {NO_MACHINE_TRIES})")
                api(f"repos/{REPO}/actions/runs/{r['id']}/rerun-failed-jobs", "POST")
            else:
                log(f"{wf} {run_url(r)} attempt {attempt}: GitHub gave no machine to {', '.join(jobs)}; "
                    f"asked for again {due} s after it ended")
        waiting = bool(lost)
        # never asked for, gone, or cancelled (a newer dispatch by someone
        # else on the branch): asked for again; a cancel is not a result
        missing = [wf for wf in GATES if wf not in latest or latest[wf]["conclusion"] == "cancelled"]
        lost = [wf for wf in missing if time.time() - self.dispatched.get((sha, wf), 0) > 600]
        if lost and self.write:
            self.record(sha, n, lost)
        if waiting or missing or any(r["status"] != "completed" for r in latest.values()):
            return ("pending", None)
        for wf, gate in GATES.items():
            r = latest[wf]
            mine = [c for c in checks if c["name"] == gate and (c.get("app") or {}).get("slug") == ACTIONS_APP
                    and (c.get("check_suite") or {}).get("id") == r.get("check_suite_id")]
            if not mine:
                self.final[sha] = ("fail", f"{wf} passed without its gate {gate}: {run_url(r)}")
                return self.final[sha]
            c = max(mine, key=lambda c: c["id"])
            if c["status"] != "completed" or c["conclusion"] != "success":
                self.final[sha] = ("fail", f"{gate} {c['conclusion']}: {run_url(r)}")
                return self.final[sha]
        self.final[sha] = ("pass", ", ".join(run_url(latest[wf]) for wf in GATES))
        return self.final[sha]

    def touches_workflows(self, base, head):
        return bool(git("diff", "--name-only", f"{base}...{head}", "--", ".github/workflows"))

    # True while there is work in hand; a pull request taken out for a
    # failure has the ones behind it built again at once
    def once(self):
        while True:
            busy, again = self.step()
            if not again:
                return busy

    # one pass: the combinations brought up to date with the queue, their
    # results read, the passing ones merged and a failing one taken out
    def step(self):
        self.gone = set()
        fetch()
        stop = git("rev-parse", "-q", "--verify", "refs/remotes/origin/queue/stop", ok=True)
        if stop.returncode == 0:
            why = git("log", "-1", "--format=%B", stop.stdout.strip())
            raise Fatal(f"the queue is stopped until queue/stop is deleted: {why}")
        base = git("rev-parse", f"refs/remotes/origin/{BASE}")
        if self.write and self.stopped_still_going():
            return True, False
        have = branches()
        prs = queued()
        for p in prs:
            why = p.refusal()
            if why:
                self.eject(p, why)
        prs = [p for p in prs if p.number not in self.gone]
        moved = False
        for p in prs:
            if p.number in have:
                old = holds(have[p.number]).get("Queue-Head")
                if old and old != p.head:
                    self.moved(p, old)
                    moved = True
        prs = [p for p in prs if p.number not in self.gone]

        # the combinations: what is on queue/<n> is kept while it still
        # holds the same heads in the same order on a tree equal to main's
        want, parent, keep = [], base, True
        for p in prs:
            if len(want) >= DEPTH:
                break
            q = have.get(p.number)
            if keep and q:
                h = holds(q)
                ps = parents(q)
                first_ok = (ps[0] == want[-1][1]) if want else (tree(ps[0]) == tree(base))
                if (len(ps) == 2 and ps[1] == p.head and h.get("Queue-Head") == p.head
                        and h.get("Queue-At") == p.queued_at and first_ok):
                    want.append((p, q))
                    parent = q
                    continue
            keep = False
            # never a head other than the one labelled, even when the push
            # came between the label and this pass
            labelled = self.head_at_label(p)
            if labelled and labelled != p.head:
                self.moved(p, labelled)
                moved = True
                continue
            git("fetch", "-q", "origin", f"refs/pull/{p.number}/head")
            if git("rev-parse", "FETCH_HEAD") != p.head:
                continue  # it moved since the listing: the next pass
            if not WRITER and self.touches_workflows(base, p.head):
                self.eject(p, "it changes .github/workflows, which GitHub's own token may not push or merge, "
                              "and the queue has no QUEUE_TOKEN. Merge it the old way: up to date with main, "
                              "its gates green.")
                continue
            r = git("merge-tree", "--write-tree", "--no-messages", parent, p.head, ok=True)
            if r.returncode:
                self.eject(p, f"it does not merge cleanly onto {BASE} and the pull requests queued before it "
                              f"({', '.join('#%d' % w[0].number for w in want) or 'none'}).")
                continue
            t = r.stdout.split()[0]
            msg = (f"queue: #{p.number} {p.title}\n\nQueue-PR: {p.number}\nQueue-Head: {p.head}\n"
                   f"Queue-At: {p.queued_at}\nQueue-Base: {base}\n")
            q = commit(t, [parent, p.head], msg)
            want.append((p, q))
            parent = q

        wanted = {p.number: q for p, q in want}
        new = [(n, q) for n, q in wanted.items() if have.get(n) != q]
        stale = [n for n in have if n not in wanted]
        if not self.write:
            self.show(want, base)
            return bool(want), False
        push(*[f"{q}:refs/heads/queue/{n}" for n, q in new], *[f":refs/heads/queue/{n}" for n in stale])
        for n in stale:
            self.cancel(n)
        for p, q in want:
            if FAILED in p.labels:
                self.unlabel(p, FAILED)
        for n, q in new:
            self.record(q, n, list(GATES))

        # results, in order: merge the passing front, take out the first failure
        passed, failed = [], False
        for p, q in want:
            state, detail = self.result(q, p.number)
            log(f"#{p.number} queue/{p.number} {q[:12]}: {state} {detail or ''}")
            if state == "pending":
                break
            if state == "nomachine":
                self.eject(p, f"GitHub had no machine for some of its jobs, so it was not tested in full: {detail}\n\n"
                              f"This is GitHub's capacity, not a failure of this pull request: no job that got a machine has "
                              f"failed so far. Queue it again (tested commit {q}).")
                failed = True
                break
            if state == "fail":
                # every combination before it passed: this pull request broke it
                self.eject(p, f"the combination of {BASE} and the pull requests up to this one failed: {detail}\n\n"
                              f"Tested commit {q}. Nothing is retried: a flaky test is a bug to fix first.")
                self.cancel(p.number)
                failed = True
                break
            passed.append((p, q))
        if passed:
            self.land(passed)
        return bool(want) or bool(stale), failed or moved

    def cancel(self, n):
        runs = api(f"repos/{REPO}/actions/runs?branch=queue/{n}&event=workflow_dispatch&per_page=50")["workflow_runs"]
        for r in runs:
            if r["status"] != "completed":
                log(f"cancel {run_url(r)} (queue/{n} is gone)")
                self.stopping.setdefault(r["id"], time.time())
                try:
                    api(f"repos/{REPO}/actions/runs/{r['id']}/cancel", "POST")
                except ApiError as e:
                    log(f"  {e}")

    # The runs this driver cancelled, until each is over: a cancel reaches
    # every job of a run, queued matrix jobs too, but takes a while, and the
    # next combination waits for the machines (20 in all). One past
    # STOP_FORCE seconds is force-cancelled
    def stopped_still_going(self):
        for rid, at in list(self.stopping.items()):
            r = api(f"repos/{REPO}/actions/runs/{rid}")
            if r["status"] == "completed":
                del self.stopping[rid]
            elif time.time() - at > STOP_FORCE:
                log(f"{run_url(r)} still {r['status']} {int(time.time() - at)} s after its cancel: force-cancelled")
                try:
                    api(f"repos/{REPO}/actions/runs/{rid}/force-cancel", "POST")
                except ApiError as e:
                    log(f"  {e}")
        if self.stopping:
            log(f"waiting for {len(self.stopping)} stopped run(s) to end before the next combination")
        return bool(self.stopping)

    # The merge of the pull request's head onto main as it is now, the two
    # commits GitHub's merge will join, must be the tree the queue tested.
    # GitHub's own test merge (refs/pull/<n>/merge) is no help here: it is
    # not made again after a merge by GitHub's own token (seen in the trial,
    # 2026-12-17), so it stays on the old main
    def merge_tree(self, cur, head):
        r = git("merge-tree", "--write-tree", "--no-messages", cur, head, ok=True)
        return None if r.returncode else r.stdout.split()[0]

    def land(self, passed):
        start = remote_base()
        cur = start
        landed = []
        for p, q in passed:
            if tree(parents(q)[0]) != tree(cur):
                log(f"#{p.number}: {BASE} moved under the queue; built again next pass")
                break
            pr = api(f"repos/{REPO}/pulls/{p.number}")
            if pr["state"] != "open" or pr["head"]["sha"] != p.head or pr["base"]["ref"] != BASE:
                log(f"#{p.number}: changed since it was tested; next pass")
                break
            if self.merge_tree(cur, p.head) != tree(q):
                # the same trees merged from a different base: built again on
                # main as it is, and tested again
                log(f"#{p.number}: its merge onto {BASE} now is not the tree tested; built again")
                push(f":refs/heads/queue/{p.number}")
                break
            detail = self.final[q][1]
            # what main's protection reads: a commit status from GitHub
            # Actions' own token, filed under no check suite (a check run
            # the API makes goes into the commit's oldest Actions suite, and
            # one in a workflow's superseded run is not seen: #392,
            # 2026-12-22). The check run stays, for the pull request's page
            self.status(p, "success", f"tested as {q[:12]}, tree {tree(q)[:12]}", detail.split(", ")[0])
            check = api(f"repos/{REPO}/check-runs", "POST", {
                "name": CHECK, "head_sha": p.head, "status": "completed", "conclusion": "success",
                "output": {"title": f"tested as {q[:12]}, tree {tree(q)[:12]}",
                           "summary": f"{BASE} at {cur} merged with this head is tree {tree(q)}, "
                                      f"tested as {q} on queue/{p.number}: {detail}"}})
            try:
                api(f"repos/{REPO}/pulls/{p.number}/merge", "PUT", {"merge_method": "merge", "sha": p.head},
                    token=WRITER or None)
            except ApiError as e:
                # the check must not outlive this attempt
                self.withdraw(p, f"the merge failed: {e}")
                log(f"#{p.number}: merge failed: {e}")
                if "is expected" in str(e):
                    # GitHub did not count what the queue posted: trying
                    # again every pass would only repeat it (#392 did, 15
                    # times). A person merges the tested tree instead
                    self.eject(p, f"its combination passed (queue/{p.number}, {q}, tree {tree(q)}), but "
                                  f"GitHub did not count the queue's `{CHECK}` and refused the merge: {e}. "
                                  f"Merge it by hand if {BASE} is still {cur}: that merge is the tree tested.")
                break
            fetch()
            new = git("rev-parse", f"refs/remotes/origin/{BASE}")
            if parents(new) != [cur, p.head] or tree(new) != tree(q):
                self.comment(p, f"The queue merged this, and {BASE} is now {new}, which is not the merge it "
                                f"tested ({q}). The queue has stopped (the branch queue/stop); look before "
                                f"anything else merges, then delete queue/stop.")
                why = f"{BASE} at {new} after merging #{p.number} is not the tested tree {tree(q)} ({q})"
                # no later driver merges anything until someone has looked
                stop = commit(tree(new), [new], why)
                push(f"{stop}:refs/heads/queue/stop")
                raise Fatal(why)
            log(f"#{p.number} merged as {new} (check {check['id']})")
            self.unlabel(p, LABEL)
            push(f":refs/heads/queue/{p.number}")
            landed.append(p)
            cur = new
        # merges by GitHub's own token start no push runs: main's cache
        # builds are asked for here (no test runs on main)
        if landed and not WRITER:
            self.dispatch(cur, BASE, start, CACHES)

    # the combination's app run, or the pull request when there is none
    def status(self, p, state, why, url=None):
        api(f"repos/{REPO}/statuses/{p.head}", "POST", {
            "state": state, "context": CHECK, "description": why[:140],
            "target_url": url or f"{SERVER}/{REPO}/pull/{p.number}"})

    def withdraw(self, p, why):
        self.status(p, "failure", f"not merged: {why}")
        api(f"repos/{REPO}/check-runs", "POST", {
            "name": CHECK, "head_sha": p.head, "status": "completed", "conclusion": "failure",
            "output": {"title": "not merged", "summary": why}})

    # a queue-tested check left green by a driver that stopped between it
    # and the merge must not let the pull request merge onto a later main
    def sweep(self):
        for p in queued():
            checks = api(f"repos/{REPO}/commits/{p.head}/check-runs?check_name={CHECK}")["check_runs"]
            mine = [c for c in checks if (c.get("app") or {}).get("slug") == ACTIONS_APP]
            green = bool(mine) and max(mine, key=lambda c: c["id"])["conclusion"] == "success"
            # statuses come newest first
            statuses = [x for x in api(f"repos/{REPO}/commits/{p.head}/statuses?per_page=100") or []
                        if x.get("context") == CHECK]
            green = green or bool(statuses) and statuses[0].get("state") == "success"
            if green:
                self.withdraw(p, "a driver stopped between testing and merging; tested again")

    def show(self, want, base):
        print(f"{BASE} {base[:12]}")
        for i, (p, q) in enumerate(want):
            st, detail = self.result(q, p.number) if q else ("unbuilt", None)
            print(f"{i + 1}. #{p.number} {p.title} [{st}] {detail or ''}")


def driver_waiting():
    runs = api(f"repos/{REPO}/actions/workflows/queue.yml/runs?branch={BASE}&per_page=20")["workflow_runs"]
    return any(r.get("status") in ("queued", "pending", "waiting", "requested") for r in runs)


def token_check():
    # what GitHub says of QUEUE_TOKEN, as statuses only (never the token):
    # its API answer for this repository, and whether git may push with it.
    # A token GitHub refuses outright (401) is dropped for this run: the
    # queue drives as it does with none (docs/design/ci.md, Tokens)
    global WRITER
    if not WRITER or not os.environ.get("GITHUB_ACTIONS"):
        return
    req = urllib.request.Request(f"{os.environ.get('GITHUB_API_URL', 'https://api.github.com')}/repos/{REPO}",
                                 headers={"Authorization": f"Bearer {WRITER}",
                                          "Accept": "application/vnd.github+json"})
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            status, push = r.status, json.load(r).get("permissions", {}).get("push")
    except urllib.error.HTTPError as e:
        status, push = e.code, None
    except OSError as e:
        status, push = type(e).__name__, None
    log(f"QUEUE_TOKEN: GET /repos/{REPO} answered {status}, push permission {push}")
    if status == 401:
        WRITER = ""
        log("::warning::QUEUE_TOKEN is refused by GitHub (401): the owner renews the secret. Until then "
            "the queue uses GitHub's own token: it dispatches main's runs after merging, and takes out "
            "pull requests that change workflow files")
        return
    r = git(*auth_args(), "push", "--dry-run", "origin", "HEAD:refs/heads/queue/token-check", ok=True)
    why = "" if r.returncode == 0 else ": " + " | ".join(r.stderr.strip().splitlines()[-2:])
    log(f"QUEUE_TOKEN: git push --dry-run {'accepted' if r.returncode == 0 else 'refused'}{why}")


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else "run"
    if cmd == "status":
        Queue(write=False).once()
        return
    token_check()
    q = Queue()
    if cmd == "once":
        q.once()
        return
    q.sweep()
    end = time.time() + HOURS * 3600
    while q.once():
        if time.time() > end:
            # a new driver takes over; it waits for this one (queue.yml's
            # concurrency group). One already waiting (started by a label)
            # does the same: GitHub would only cancel it for a second
            if not driver_waiting():
                api(f"repos/{REPO}/actions/workflows/queue.yml/dispatches", "POST", {"ref": BASE})
            return
        time.sleep(POLL)


if __name__ == "__main__":
    try:
        main()
    except Fatal as e:
        log(f"::error::{e}")
        sys.exit(1)
