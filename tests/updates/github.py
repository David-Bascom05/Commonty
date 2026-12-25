"""GitHub's REST API as the release gate asks it (core/cli/src/releases/checks.rs,
.github/release/gate.py): main is protected, any commit asked about is on it,
and every workflow's complete run of it passed. /tmp/github-checks changes
that: failure, pending, missing, branch (the runs were on another branch),
queue (they are the merge queue's), foreign (another repository's), off-main,
unprotected or tag-main (a tag named main exists). Each commit asked about
goes in /tmp/github-asked."""
import json
import os
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import parse_qs, urlparse

REPO = "David-Bascom05/Commonty"
WORKFLOWS = ["app", "os", "proofs", "deps", "storage", "vm"]
MAIN = "f" * 40


def outcome():
    try:
        return open("/tmp/github-checks").read().strip()
    except FileNotFoundError:
        return "success"


def runs(sha, state):
    out = []
    for number, name in enumerate(WORKFLOWS, 1):
        if state == "missing" and name == "storage":
            continue
        done = state != "pending" or name != "os"
        out.append({
            "path": f".github/workflows/{name}.yml", "head_sha": sha, "event": "workflow_dispatch",
            "head_branch": {"branch": "storage-retention", "queue": "queue/7"}.get(state, "main"),
            "display_title": f"{name} queue/base {MAIN}" if state == "queue" else name,
            "head_repository": {"full_name": "someone/Commonty" if state == "foreign" else REPO},
            "id": number, "run_number": number, "status": "completed" if done else "in_progress",
            "conclusion": ("failure" if state == "failure" and name == "proofs" else "success") if done else None,
        })
    return out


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
        if path == "/actions/runs":
            sha = parse_qs(url.query).get("head_sha", [""])[0]
            with open("/tmp/github-asked", "a") as asked:
                asked.write(sha + "\n")
            listed = runs(sha, state)
            return self.answer({"total_count": len(listed), "workflow_runs": listed})
        self.send_error(404)

    def answer(self, value, status=200):
        body = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


HTTPServer(("127.0.0.1", int(os.environ.get("PORT", "8099"))), GitHub).serve_forever()
