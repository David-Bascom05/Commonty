#!/usr/bin/env python3
# A stand-in for `gh` and GitHub for the merge queue's tests (queue.sh):
# pull requests, labels, runs, checks and protected merges kept in
# $FAKE_STATE, branches in the bare repository $FAKE_ORIGIN. Called as gh
# (`gh api ...`) by .github/queue.py, and with a command of its own by the
# test, which plays the people and the runners.
import json
import os
import subprocess
import sys

STATE = os.environ["FAKE_STATE"]
ORIGIN = os.environ["FAKE_ORIGIN"]
GATES = {"app.yml": "app-required", "os.yml": "os-required",
         "proofs.yml": "proofs-required", "deps.yml": "cargo-deny"}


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
        mine = [c for c in s["checks"] if c["head_sha"] == pr["head_sha"] and c["name"] == name]
        if not mine or max(mine, key=lambda c: c["id"])["conclusion"] != "success":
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
        s["runs"].append({"id": len(s["runs"]) + 1, "path": f".github/workflows/{wf}", "head_sha": sha,
                          "head_branch": ref, "event": "workflow_dispatch", "status": "queued", "conclusion": None,
                          "inputs": body.get("inputs", {})})
        s["log"].append(f"dispatch {wf} {ref} {sha[:8]} base {body.get('inputs', {}).get('base', '')[:8]}")
        return 204, None
    if rest[:2] == ["actions", "runs"] and len(rest) == 2:
        runs = [r for r in s["runs"] if r["event"] == q.get("event", r["event"])
                and r["head_sha"] == q.get("head_sha", r["head_sha"])
                and r["head_branch"] == q.get("branch", r["head_branch"])]
        return 200, {"workflow_runs": runs}
    if rest[:2] == ["actions", "runs"] and rest[3] == "cancel":
        r = s["runs"][int(rest[2]) - 1]
        if r["status"] != "completed":
            r.update(status="completed", conclusion="cancelled")
        return 202, {}
    if rest[0] == "commits" and rest[2] == "check-runs":
        cs = [dict(c, app={"slug": c["app"]}) for c in s["checks"] if c["head_sha"] == rest[1]
              and c["name"] == q.get("check_name", c["name"])]
        return 200, {"check_runs": cs}
    if rest == ["check-runs"] and method == "POST":
        c = {"id": len(s["checks"]) + 1, "name": body["name"], "head_sha": body["head_sha"],
             "status": body["status"], "conclusion": body["conclusion"], "app": "github-actions"}
        s["checks"].append(c)
        s["log"].append(f"check {c['name']} {c['conclusion']} on {c['head_sha'][:8]}")
        return 201, dict(c, app={"slug": c["app"]})
    return 404, {"message": f"fake: no {method} {path}"}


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
def ci(s):
    for r in s["runs"]:
        if r["status"] == "completed":
            continue
        files = git("ls-tree", "--name-only", r["head_sha"]).stdout.split()
        if set(files) & set(s.get("hold", [])):
            r["status"] = "in_progress"
            continue
        wf = os.path.basename(r["path"])
        ok = f"fail-{wf.removesuffix('.yml')}" not in files
        r.update(status="completed", conclusion="success" if ok else "failure")
        s["checks"].append({"id": len(s["checks"]) + 1, "name": GATES[wf], "head_sha": r["head_sha"],
                            "status": "completed", "conclusion": r["conclusion"], "app": "github-actions"})


def main():
    if sys.argv[1] == "api":
        return gh(sys.argv[1:])
    cmd, args = sys.argv[1], sys.argv[2:]
    if cmd == "init":
        save({"repo": args[0], "clock": 0, "prs": {}, "runs": [], "checks": [], "comments": [], "log": [],
              "required": ["queue-tested"], "tamper": [], "tamper_final": [], "hold": []})
        return
    s = load()
    if cmd == "open":  # number ref [author] [head_repo]
        n = int(args[0])
        s["prs"][str(n)] = {"number": n, "title": f"change {n}", "ref": args[1], "head_sha": rev(f"refs/heads/{args[1]}"),
                            "base": "main", "author": args[2] if len(args) > 2 else s["repo"].split("/")[0],
                            "head_repo": args[3] if len(args) > 3 else s["repo"], "state": "open",
                            "labels": [], "events": [], "created": now(s)}
        git("update-ref", f"refs/pull/{n}/head", s["prs"][str(n)]["head_sha"])
    elif cmd == "sync":  # number: the branch moved
        pr = s["prs"][args[0]]
        pr["head_sha"] = rev(f"refs/heads/{pr['ref']}")
        git("update-ref", f"refs/pull/{args[0]}/head", pr["head_sha"])
    elif cmd == "label":
        code, _ = api(s, "POST", f"repos/{s['repo']}/issues/{args[0]}/labels", {"labels": [args[1]]})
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
