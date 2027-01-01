#!/usr/bin/env python3
# A stand-in for `gh` and GitHub for the merge queue's tests (queue.sh):
# pull requests, labels, runs, checks and protected merges kept in
# $FAKE_STATE, branches in the bare repository $FAKE_ORIGIN. Called as gh
# (`gh api ...`) by .github/queue.py, and with a command of its own by the
# test, which plays the people and the runners.
import datetime
import json
import os
import subprocess
import sys

STATE = os.environ["FAKE_STATE"]
ORIGIN = os.environ["FAKE_ORIGIN"]
GATES = {"app.yml": "app-required", "os.yml": "os-required",
         "proofs.yml": "proofs-required", "deps.yml": "cargo-deny",
         "storage.yml": "storage-required", "vm.yml": "vm-required"}


def load():
    with open(STATE) as f:
        return json.load(f)


def save(s):
    with open(STATE, "w") as f:
        json.dump(s, f, indent=1)


def git(*args, ok=False, inp=None):
    r = subprocess.run(["git", "-C", ORIGIN, *args], capture_output=True, text=True, input=inp)
    if r.returncode and not ok:
        sys.exit(f"fake: git {' '.join(args)}: {r.stderr}")
    return r


def rev(ref):
    r = git("rev-parse", "--verify", "-q", ref, ok=True)
    return r.stdout.strip() if r.returncode == 0 else None


def now(s):
    s["clock"] += 1
    return f"2026-01-01T00:{s['clock'] // 60:02d}:{s['clock'] % 60:02d}Z"


def commit(t, parents, msg):
    env = dict(os.environ, GIT_AUTHOR_NAME="GitHub", GIT_AUTHOR_EMAIL="noreply@github.com",
               GIT_COMMITTER_NAME="GitHub", GIT_COMMITTER_EMAIL="noreply@github.com")
    args = ["git", "-C", ORIGIN, "commit-tree", t]
    for p in parents:
        args += ["-p", p]
    return subprocess.run(args + ["-m", msg], capture_output=True, text=True, env=env, check=True).stdout.strip()


# GitHub's merge of a pull request onto its base as it is now; a pull
# request in $s.tamper comes out with a file the queue never tested
def merge_of(s, pr):
    base, head = rev(f"refs/heads/{pr['base']}"), pr["head_sha"]
    r = git("merge-tree", "--write-tree", "--no-messages", base, head, ok=True)
    if r.returncode:
        return None
    t = r.stdout.split()[0]
    if pr["number"] in s.get("tamper", []):
        blob = git("hash-object", "-w", "--stdin", inp="surprise\n").stdout.strip()
        entries = git("ls-tree", t).stdout + f"100644 blob {blob}\tsurprise\n"
        t = git("mktree", inp=entries).stdout.strip()
    return commit(t, [base, head], f"Merge pull request #{pr['number']} from {s['repo'].split('/')[0]}/{pr['ref']}")


def pr_json(s, pr):
    out = {"number": pr["number"], "state": "closed" if pr["state"] != "open" else "open",
           "merged": pr["state"] == "merged", "head": {"sha": pr["head_sha"], "ref": pr["ref"]},
           "base": {"ref": pr["base"]}, "labels": [{"name": x} for x in pr["labels"]],
           "mergeable": None, "merge_commit_sha": None}
    if pr["state"] == "open":
        m = merge_of(s, pr)
        out["mergeable"] = m is not None
        if m:
            git("update-ref", f"refs/pull/{pr['number']}/merge", m)
            out["merge_commit_sha"] = m
    return out


def graphql(s):
    nodes = []
    for pr in s["prs"].values():
        if pr["state"] != "open" or "queue" not in pr["labels"]:
            continue
        nodes.append({
            "number": pr["number"], "title": pr["title"], "headRefName": pr["ref"], "headRefOid": pr["head_sha"],
            "isDraft": pr.get("draft", False), "baseRefName": pr["base"], "createdAt": pr["created"],
            "author": {"login": pr["author"]}, "headRepository": {"nameWithOwner": pr["head_repo"]},
            "labels": {"nodes": [{"name": x} for x in pr["labels"]]},
            "timelineItems": {"nodes": [{"createdAt": e["at"], "label": {"name": e["label"]}} for e in pr["events"]]}})
    return {"data": {"repository": {"pullRequests": {"nodes": nodes}}}}


def protected_merge(s, pr, body):
    if pr["state"] != "open":
        return 405, {"message": "Pull Request is not mergeable"}
    if body.get("sha") != pr["head_sha"]:
        return 409, {"message": "Head branch was modified. Review and try the merge again."}
    if body.get("merge_method") != "merge":
        return 405, {"message": "merge commits only"}
    for name in s["required"]:
        # GitHub Actions' own, as main's protection names its source. A check
        # run in a superseded workflow run's suite is not seen (checks_unseen,
        # #392); statuses_unseen: neither is anything else
        mine = [c for c in s["checks"] if c["head_sha"] == pr["head_sha"] and c["name"] == name
                and not s.get("checks_unseen")]
        st = [x for x in s.get("statuses", []) if x["sha"] == pr["head_sha"] and x["context"] == name
              and x["creator"] == "github-actions[bot]" and not s.get("statuses_unseen")]
        green = (bool(mine) and max(mine, key=lambda c: c["id"])["conclusion"] == "success") or \
                (bool(st) and st[-1]["state"] == "success")
        if not green:
            return 405, {"message": f"Required status check \"{name}\" is expected."}
    m = merge_of(s, pr)
    if not m:
        return 405, {"message": "Pull Request is not mergeable"}
    if pr["number"] in s.get("tamper_final", []):
        # the merge itself differs from the test merge the queue compared
        blob = git("hash-object", "-w", "--stdin", inp="late surprise\n").stdout.strip()
        t = git("mktree", inp=git("ls-tree", m).stdout + f"100644 blob {blob}\tlate\n").stdout.strip()
        m = commit(t, [rev(f"refs/heads/{pr['base']}"), pr["head_sha"]], "tampered")
    git("update-ref", f"refs/heads/{pr['base']}", m)
    pr["state"] = "merged"
    s["log"].append(f"merged #{pr['number']} as {m}")
    return 200, {"merged": True, "sha": m}


def api(s, method, path, body):
    path, _, query = path.partition("?")
    q = dict(kv.split("=", 1) for kv in query.split("&") if kv)
    parts = path.split("/")
    if path == "graphql":
        return 200, graphql(s)
    assert parts[:3] == ["repos", *s["repo"].split("/")], path
    rest = parts[3:]
    if rest[0] == "pulls" and len(rest) == 2:
        return 200, pr_json(s, s["prs"][rest[1]])
    if rest[0] == "pulls" and rest[2:] == ["merge"]:
        return protected_merge(s, s["prs"][rest[1]], body)
    if rest[0] == "issues":
        pr = s["prs"][rest[1]]
        if rest[2] == "comments":
            s["comments"].append({"pr": pr["number"], "body": body["body"]})
            return 201, {}
        if rest[2] == "labels" and method == "POST":
            for x in body["labels"]:
                if x not in pr["labels"]:
                    pr["labels"].append(x)
                pr["events"].append({"label": x, "at": now(s)})
            return 200, []
        if rest[2] == "labels" and method == "DELETE":
            if rest[3] not in pr["labels"]:
                return 404, {"message": "Label does not exist"}
            pr["labels"].remove(rest[3])
            return 200, []
    if rest[:2] == ["actions", "workflows"] and rest[3] == "dispatches":
        ref, wf = body["ref"], rest[2]
        sha = rev(f"refs/heads/{ref}")
        if not sha:
            return 422, {"message": f"No ref found for: {ref}"}
        if ref.startswith("queue/"):
            for r in s["runs"]:
                if r["head_branch"] == ref and r["path"].endswith(wf) and r["status"] != "completed":
                    r.update(status="completed", conclusion="cancelled")
        r = new_run(s, wf, ref, sha, "workflow_dispatch", s.get("actor", "github-actions[bot]"))
        r["inputs"] = body.get("inputs", {})
        base = r["inputs"].get("base", "")
        # run-name in the gated workflows
        r["display_title"] = f"{wf.removesuffix('.yml')} queue/base {base}" if base else ref
        s["log"].append(f"dispatch {wf} {ref} {sha[:8]} base {base[:8]}")
        if not body.get("return_run_details") or s.get("no_run_details"):
            return 204, None
        return 200, {"workflow_run_id": r["id"], "run_url": "", "html_url": ""}
    if rest[:2] == ["actions", "runs"] and len(rest) == 2:
        runs = [r for r in s["runs"] if r["event"] == q.get("event", r["event"])
                and r["head_sha"] == q.get("head_sha", r["head_sha"])
                and r["head_branch"] == q.get("branch", r["head_branch"])]
        return 200, {"workflow_runs": runs}
    if rest[:2] == ["actions", "runs"] and len(rest) == 3:
        return 200, s["runs"][int(rest[2]) - 1]
    if rest[:2] == ["actions", "workflows"] and rest[3:] == ["runs"]:
        runs = [r for r in s["runs"] if r["path"] == f".github/workflows/{rest[2]}"
                and q.get("status", r["conclusion"]) == r["conclusion"]]
        return 200, {"workflow_runs": list(reversed(runs))}
    if rest[:2] == ["git", "commits"]:
        return 200, {"sha": rest[2], "tree": {"sha": git("rev-parse", f"{rest[2]}^{{tree}}").stdout.strip()}}
    if rest[:2] == ["actions", "runs"] and len(rest) == 6 and rest[3] == "attempts" and rest[5] == "jobs":
        return 200, {"jobs": s["runs"][int(rest[2]) - 1]["attempts"].get(rest[4], [])}
    if rest[:2] == ["actions", "runs"] and rest[3] == "rerun-failed-jobs" and method == "POST":
        r = s["runs"][int(rest[2]) - 1]
        if r["status"] != "completed" or r["conclusion"] == "success":
            return 403, {"message": "This workflow run cannot be rerun"}
        r.update(status="queued", conclusion=None, run_attempt=r["run_attempt"] + 1,
                 triggering_actor={"login": s.get("token_actor", "github-actions[bot]")})
        s["log"].append(f"rerun {os.path.basename(r['path'])} run {r['id']} attempt {r['run_attempt']}")
        return 201, {}
    if rest[:2] == ["actions", "runs"] and rest[3] in ("cancel", "force-cancel"):
        r = s["runs"][int(rest[2]) - 1]
        if r["status"] != "completed":
            # slow_cancel: the run ends only at the runners' next turn (ci)
            if s.get("slow_cancel") and rest[3] == "cancel":
                r["status"] = "stopping"
            else:
                r.update(status="completed", conclusion="cancelled")
            s["log"].append(f"{rest[3]} run {r['id']}")
        return 202, {}
    if rest[0] == "commits" and rest[2] == "check-runs":
        cs = [dict(c, app={"slug": c["app"]}) for c in s["checks"] if c["head_sha"] == rest[1]
              and c["name"] == q.get("check_name", c["name"])]
        return 200, {"check_runs": cs}
    if rest == ["activity"]:
        # the repository's pushes, newest first, as GitHub lists them
        acts = [a for a in s.get("activity", []) if a["ref"] == q.get("ref", a["ref"])]
        return 200, list(reversed(acts))
    if rest[0] == "statuses" and method == "POST":
        x = {"sha": rest[1], "context": body["context"], "state": body["state"],
             "target_url": body.get("target_url"), "creator": s.get("token_actor", "github-actions[bot]")}
        s.setdefault("statuses", []).append(x)
        s["log"].append(f"status {x['context']} {x['state']} on {x['sha'][:8]}")
        return 201, x
    if rest[0] == "commits" and rest[2:] == ["statuses"]:
        return 200, [x for x in reversed(s.get("statuses", [])) if x["sha"] == rest[1]]
    if rest == ["check-runs"] and method == "POST":
        c = {"id": len(s["checks"]) + 1, "name": body["name"], "head_sha": body["head_sha"],
             "status": body["status"], "conclusion": body["conclusion"], "app": "github-actions",
             "output": body.get("output", {})}
        s["checks"].append(c)
        s["log"].append(f"check {c['name']} {c['conclusion']} on {c['head_sha'][:8]}")
        return 201, dict(c, app={"slug": c["app"]})
    return 404, {"message": f"fake: no {method} {path}"}


def stamp():
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def new_run(s, wf, branch, sha, event, actor, status="queued", conclusion=None):
    r = {"id": len(s["runs"]) + 1, "path": f".github/workflows/{wf}", "head_sha": sha, "head_branch": branch,
         "event": event, "status": status, "conclusion": conclusion, "triggering_actor": {"login": actor},
         "repository": {"id": 1}, "head_repository": {"id": 1}, "run_attempt": 1, "attempts": {},
         "updated_at": stamp(), "head_commit": {"id": sha, "tree_id": git("rev-parse", f"{sha}^{{tree}}").stdout.strip()}}
    r["check_suite_id"] = 1000 + r["id"]
    s["runs"].append(r)
    return r


def gh(argv):
    assert argv[0] == "api", argv
    method, path, body = "GET", None, None
    i = 1
    while i < len(argv):
        a = argv[i]
        if a == "-X":
            method = argv[i + 1]
            i += 2
        elif a == "-f":
            i += 2
        elif a == "--input":
            body = json.loads(sys.stdin.read())
            i += 2
        else:
            path = a
            i += 1
    s = load()
    code, out = api(s, method, path, body)
    save(s)
    if code >= 400:
        print(json.dumps(out))
        print(f"gh: {out['message']} (HTTP {code})", file=sys.stderr)
        sys.exit(1)
    if out is not None:
        print(json.dumps(out))


# the runners: every run waiting finishes; a gate fails when its tree has
# fail-<workflow> in it, and a run stays pending while its tree has a file
# named in $s.hold
def job_of(r, spec, n):
    """A job as GitHub lists it, from a test's {name, conclusion, machine, step}"""
    machine = spec.get("machine", True)
    steps = [{"name": "Set up job", "started_at": stamp(), "conclusion": "success"}] if machine else []
    if machine and spec.get("step"):
        steps.append({"name": spec["step"], "started_at": stamp(), "conclusion": spec.get("conclusion")})
    return {"id": r["id"] * 100 + n, "name": spec["name"], "conclusion": spec.get("conclusion"),
            "status": "completed" if spec.get("conclusion") else ("in_progress" if machine else "queued"),
            "runner_name": "GitHub Actions 7" if machine else "", "steps": steps,
            "html_url": f"https://github.com/owner/repo/actions/runs/{r['id']}/job/{r['id'] * 100 + n}"}


def ci(s):
    for r in s["runs"]:
        if r["status"] == "completed":
            continue
        # midway: wf -> the jobs of a run still going (it stays in progress)
        wf = os.path.basename(r["path"])
        if wf in s.get("midway", {}) and r["status"] != "stopping":
            r["status"] = "in_progress"
            r["attempts"][str(r["run_attempt"])] = [job_of(r, j, i) for i, j in enumerate(s["midway"][wf], 1)]
            continue
        if r["status"] == "stopping":
            r.update(status="completed", conclusion="cancelled", updated_at=stamp())
            continue
        files = git("ls-tree", "--name-only", r["head_sha"]).stdout.split()
        if set(files) & set(s.get("hold", [])):
            r["status"] = "in_progress"
            continue
        wf = os.path.basename(r["path"])
        ok = f"fail-{wf.removesuffix('.yml')}" not in files or r["id"] in s.get("force", [])
        # together: files that break app.yml only when a tree has them all
        if wf == "app.yml" and any(set(pair) <= set(files) for pair in s.get("together", [])):
            ok = False
        ran = {"runner_name": "GitHub Actions 7", "steps": [{"name": "Set up job", "started_at": stamp()}]}
        # a gate job of its own is skipped where all passed; cargo-deny is the test itself
        passed = "success" if wf == "deps.yml" else "skipped"
        jobs = [dict(ran, name=GATES[wf], conclusion=passed if ok else "failure")]
        # no_machine: wf -> attempts GitHub gives one of its jobs no machine
        # (cancelled unstarted, as "not acquired by Runner"); cut_short: wf ->
        # a job that got a machine and was cancelled (a timeout)
        nm = s.get("no_machine", {})
        if ok and nm.get(wf, 0) > 0:
            nm[wf] -= 1
            ok = False
            jobs = [dict(ran, name="linux", conclusion="success"),
                    {"name": "platforms (macos-latest)", "conclusion": "cancelled", "runner_name": "", "steps": []},
                    dict(ran, name=GATES[wf], conclusion="failure")]
            if wf in s.get("cut_short", []):
                jobs.append(dict(ran, name="walk", conclusion="cancelled"))
        for j in jobs:
            j["run_id"] = r["id"]
        r["attempts"][str(r["run_attempt"])] = jobs + [{"name": "queue-runs", "conclusion": "neutral",
                                                         "runner_name": "", "steps": []}]
        r.update(status="completed", conclusion="success" if ok else "failure", updated_at=stamp())
        s["checks"].append({"id": len(s["checks"]) + 1, "name": GATES[wf], "head_sha": r["head_sha"],
                            "status": "completed", "conclusion": passed if ok else r["conclusion"], "app": "github-actions",
                            "check_suite": {"id": r["check_suite_id"]}})


def main():
    if sys.argv[1] == "api":
        return gh(sys.argv[1:])
    cmd, args = sys.argv[1], sys.argv[2:]
    if cmd == "init":
        save({"repo": args[0], "clock": 0, "prs": {}, "runs": [], "checks": [], "comments": [], "log": [],
              "required": ["queue-tested"], "tamper": [], "tamper_final": [], "hold": [], "force": []})
        return
    s = load()
    if cmd == "open":  # number ref [author] [head_repo]
        n = int(args[0])
        s["prs"][str(n)] = {"number": n, "title": f"change {n}", "ref": args[1], "head_sha": rev(f"refs/heads/{args[1]}"),
                            "base": "main", "author": args[2] if len(args) > 2 else s["repo"].split("/")[0],
                            "head_repo": args[3] if len(args) > 3 else s["repo"], "state": "open",
                            "labels": [], "events": [], "created": now(s)}
        git("update-ref", f"refs/pull/{n}/head", s["prs"][str(n)]["head_sha"])
        s.setdefault("activity", []).append({"ref": f"refs/heads/{args[1]}", "activity_type": "branch_creation",
                                             "after": s["prs"][str(n)]["head_sha"], "timestamp": now(s)})
    elif cmd == "sync":  # number: the branch moved
        pr = s["prs"][args[0]]
        pr["head_sha"] = rev(f"refs/heads/{pr['ref']}")
        git("update-ref", f"refs/pull/{args[0]}/head", pr["head_sha"])
        s.setdefault("activity", []).append({"ref": f"refs/heads/{pr['ref']}", "activity_type": "push",
                                             "after": pr["head_sha"], "timestamp": now(s)})
    elif cmd == "label":
        code, _ = api(s, "POST", f"repos/{s['repo']}/issues/{args[0]}/labels", {"labels": [args[1]]})
    elif cmd == "run":  # workflow branch event actor conclusion sha: a finished run, its id printed
        r = new_run(s, args[0], args[1], args[5], args[2], args[3], "completed", args[4])
        print(r["id"])
    elif cmd == "mark":  # run-id gate-job step [conclusion]: a step GitHub records in a run
        r = s["runs"][int(args[0]) - 1]
        r["attempts"].setdefault(str(r["run_attempt"]), []).append(
            {"name": args[1], "run_id": r["id"], "conclusion": "success", "runner_name": "GitHub Actions 7",
             "steps": [{"name": args[2], "conclusion": args[3] if len(args) > 3 else "success"}]})
    elif cmd == "conclude":  # run-id conclusion: a run that ran a job and ended so
        r = s["runs"][int(args[0]) - 1]
        r.update(status="completed", conclusion=args[1], updated_at=stamp())
        r["attempts"][str(r["run_attempt"])] = [
            {"name": "linux", "run_id": r["id"], "conclusion": args[1], "runner_name": "GitHub Actions 7",
             "steps": [{"name": "Set up job", "started_at": stamp()}]}]
    elif cmd == "copy-title":  # from to: the run name a dispatch with the same base gets
        s["runs"][int(args[1]) - 1]["display_title"] = s["runs"][int(args[0]) - 1]["display_title"]
    elif cmd == "rehint":  # sha workflow run-id: the queue-runs record rewritten
        for c in s["checks"]:
            if c["head_sha"] == args[0] and c["name"] == "queue-runs":
                body = json.loads(c["output"]["summary"])
                body["runs"][args[1]] = [int(args[2])]
                c["output"]["summary"] = json.dumps(body)
    elif cmd == "ci":
        ci(s)
    elif cmd == "set":
        s[args[0]] = json.loads(args[1])
    elif cmd == "get":
        save(s)
        print(json.dumps(s[args[0]]))
        return
    save(s)


if __name__ == "__main__":
    main()
