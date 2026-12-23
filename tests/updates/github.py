"""GitHub's REST API as the release gate asks it: main is protected and
requires the check `required`; any commit asked about is on main, a merge the
queue made (its two parents BASE and HEAD, the tree of the queue's commit
QUEUE built from them), and every workflow of the release gate's floor
(core/cli/src/releases/checks.rs) passed in the queue's run of QUEUE, with
its gate job, storage's tests and `required`. /tmp/github-checks changes
that: failure, pending, missing, skipped (storage's `tests` skipped while its
gate passed), branch (the runs were on another branch), foreign (another
repository's runs), off-main, unprotected, tag-main (a tag named main
exists) or admin (a commit the queue did not make). Each commit asked about
goes in /tmp/github-asked."""
import json
import os
import re
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import parse_qs, urlparse

REPO = "David-Bascom05/Commonty"
# the floor's workflows and the jobs the gate asks of each
WORKFLOWS = {"app": ["app-required"], "os": ["os-required"], "proofs": ["proofs-required"],
             "deps": ["cargo-deny"], "storage": ["storage-required", "tests"], "vm": ["vm-required", "vm (boot)"]}
MAIN = "f" * 40
BASE, HEAD, QUEUE, TREE = "a" * 40, "b" * 40, "e" * 40, "d" * 40


def outcome():
    try:
        return open("/tmp/github-checks").read().strip()
    except FileNotFoundError:
        return "success"


def runs(sha, state):
    if sha == BASE:
        # main before: fully tested, every floor workflow dispatched by hand
        # on main at that commit with no base, where the gate's chain ends
        return [dict(r, head_sha=BASE, head_branch="main", display_title=r["path"].split("/")[-1].removesuffix(".yml"),
                     triggering_actor={"login": "David-Bascom05"}, head_commit={"id": BASE, "tree_id": "c" * 40},
                     id=r["id"] + 100, check_suite_id=r["check_suite_id"] + 1000)
                for r in runs(QUEUE, "success")]
    out = []
    for number, name in enumerate(WORKFLOWS, 1):
        if state == "missing" and name == "storage":
            continue
        done = state != "pending" or name != "os"
        out.append({
            "path": f".github/workflows/{name}.yml", "head_sha": sha, "event": "workflow_dispatch",
            "head_branch": "storage-retention" if state == "branch" else "queue/7",
            "triggering_actor": {"login": "github-actions[bot]"}, "display_title": f"{name} queue/base {BASE}",
            "head_commit": {"id": sha, "tree_id": TREE},
            "head_repository": {"full_name": "someone/Commonty" if state == "foreign" else REPO},
            "id": number, "check_suite_id": number * 10, "run_number": number, "run_attempt": 1,
            "status": "completed" if done else "in_progress",
            "conclusion": ("failure" if state == "failure" and name == "proofs" else "success") if done else None,
        })
    return out


def checks(sha, state):
    return [{"id": r["check_suite_id"] * 100 + i, "name": job, "head_sha": sha, "check_suite": {"id": r["check_suite_id"]},
             "status": r["status"], "conclusion": "skipped" if state == "skipped" and job == "tests" else r["conclusion"]}
            for r in runs(sha, state)
            for i, job in enumerate(["required", *WORKFLOWS[r["path"].split("/")[-1].removesuffix(".yml")]])]


class GitHub(BaseHTTPRequestHandler):
    def do_GET(self):
        url = urlparse(self.path)
        path = url.path.removeprefix(f"/repos/{REPO}")
        state = outcome()
        if path == "/branches/main":
            # protection as any token reads it; GitHub Actions' token cannot
            # read /branches/main/protection (it needs Administration)
            if state == "unprotected":
                protection = {"enabled": False, "required_status_checks": {
                    "enforcement_level": "off", "contexts": [], "checks": []}}
            else:
                protection = {"enabled": True, "required_status_checks": {"enforcement_level": "non_admins",
                    "contexts": ["required"], "checks": [{"context": "required", "app_id": 15368}]}}
            return self.answer({"name": "main", "commit": {"sha": MAIN}, "protected": state != "unprotected",
                                "protection": protection})
        if path == "/branches/main/protection":
            return self.answer({"message": "Resource not accessible by integration"}, 403)
        if path == "/git/matching-refs/tags/main":
            return self.answer([{"ref": "refs/tags/main"}] if state == "tag-main" else [])
        if path.startswith("/compare/"):
            return self.answer({"status": "diverged" if state == "off-main" else "ahead"})
        found = re.fullmatch(r"/git/commits/([0-9a-f]+)", path)
        if found:
            sha = found.group(1)
            if sha == BASE:
                return self.answer({"sha": BASE, "tree": {"sha": "c" * 40}, "parents": [{"sha": "9" * 40}],
                                    "committer": {"date": "2026-12-21T00:00:00Z"}, "message": "a fully tested commit"})
            if sha == QUEUE:
                return self.answer({"sha": QUEUE, "tree": {"sha": TREE}, "parents": [{"sha": BASE}, {"sha": HEAD}],
                                    "committer": {"date": "2026-12-22T00:00:00Z"},
                                    "message": f"queue: #7 a change\n\nQueue-PR: 7\nQueue-Head: {HEAD}\n"
                                               f"Queue-At: 2026-12-22T00:00:00Z\nQueue-Base: {BASE}\n"})
            with open("/tmp/github-asked", "a") as asked:
                asked.write(sha + "\n")
            parents = [{"sha": BASE}] if state == "admin" else [{"sha": BASE}, {"sha": HEAD}]
            return self.answer({"sha": sha, "tree": {"sha": TREE}, "parents": parents,
                                "committer": {"date": "2026-12-22T00:10:00Z"}, "message": "Merge pull request #7"})
        found = re.fullmatch(r"/actions/workflows/([a-z]+)\.yml/runs", path)
        if found:
            listed = [r for r in runs(QUEUE, state) if r["path"] == f".github/workflows/{found.group(1)}.yml"]
            return self.answer({"total_count": len(listed), "workflow_runs": listed})
        if path == "/actions/runs":
            sha = parse_qs(url.query).get("head_sha", [""])[0]
            listed = runs(sha, state)
            return self.answer({"total_count": len(listed), "workflow_runs": listed})
        found = re.fullmatch(r"/commits/([0-9a-f]+)/check-runs", path)
        if found:
            # the gates ask for every attempt's (filter=all); there is one here
            listed = checks(found.group(1), state)
            return self.answer({"total_count": len(listed), "check_runs": listed})
        found = re.fullmatch(r"/actions/runs/(\d+)/attempts/(\d+)/jobs", path)
        if found:
            # each run's one attempt: its jobs are its check runs
            run_id, attempt = int(found.group(1)), int(found.group(2))
            if attempt != 1:
                return self.send_error(404)
            listed = [{"id": c["id"], "name": c["name"], "conclusion": c["conclusion"], "status": c["status"],
                       "runner_name": "GitHub Actions 1", "steps": [{"started_at": "2026-12-22T00:00:00Z"}]}
                      for c in checks(QUEUE, state) + checks(BASE, state)
                      if c["check_suite"]["id"] in (run_id * 10, (run_id - 100) * 10 + 1000)]
            return self.answer({"total_count": len(listed), "jobs": listed})
        self.send_error(404)

    def answer(self, value, status=200):
        body = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


HTTPServer(("127.0.0.1", int(os.environ.get("PORT", "8099"))), GitHub).serve_forever()
