# git.commonty.org's page, served as a box serves it (docs/design/git.md,
# Pages), with the API answered from the fixtures below: the page's own test
# (tests/default.nix, git-site), and a preview while building it.
#   python3 site.py <site folder> <port>
import json
import os
import posixpath
import sys
import time
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

SITE = sys.argv[1]
PORT = int(sys.argv[2])
NOW = int(time.time())
HOUR = 3600
DAY = 86400

CSP = ("default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; "
       "object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'")
TYPES = {".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8",
         ".svg": "image/svg+xml", ".woff2": "font/woff2", ".txt": "text/plain; charset=utf-8"}


def person(name, ago):
    return {"name": name, "email": f"{name}@commonty.org", "time": NOW - ago}


def summary(cid, text, name, ago, parents=None):
    return {"id": cid, "summary": text, "author": person(name, ago), "committer": person(name, ago), "parents": parents or []}


def repo(owner, name, desc, lang, ago, public=True, branches=3, commits=12):
    return {"owner": owner, "name": name, "description": desc, "topics": [], "defaultBranch": "main", "public": public,
            "updated": NOW - ago, "branches": branches, "tags": 0, "cloneUrl": f"https://git.commonty.org/{owner}/{name}.git",
            "conflicts": [], "language": lang, "commits": commits, "stars": 0}


def thread(n, kind, title, author, ago, **more):
    return {"number": n, "kind": kind, "title": title, "author": author, "state": "open", "created": NOW - ago, "labels": [],
            "comments": 0, "draft": False, "locked": False, "verified": True, **more}


C1 = "f4e1770" + "a" * 33
C2 = "6a07d66" + "b" * 33
C3 = "c8fd75c" + "c" * 33
REPOS = [
    repo("david", "commonty", "NixOS for the boxes that run a household's services.", "Rust", 3 * HOUR, commits=412, branches=14),
    repo("david", "dbcan", "CAN protocol, register compiler and gs_usb adapter firmware.", "C", 20 * DAY),
    repo("ann", "recipes", "Family recipes, one Markdown file each.", "Markdown", DAY),
    repo("sam", "home-assistant", "Automations for the house.", "YAML", 3 * DAY),
]
REPOS[2]["stars"] = 1200
REPOS[0]["stars"] = 3
TAKES = {"openIssues": "members", "commentIssues": "off", "openPulls": "members", "commentPulls": "members", "react": "members"}
ISSUE = thread(1, "issue", "It says <b>nothing</b>", "ann", DAY, labels=["bug"], comments=1)
PULL = thread(2, "pull", "Say something", "ann", HOUR, head="louder", base="main", headRepo="ann/commonty")
README = """# Commonty

![The box](docs/box.svg)
![Elsewhere](https://elsewhere.example/x.png)

NixOS for the boxes that run a household's services.

- [`docs/design/`](docs/design/): what we are building and why.
- [`docs/internal/`](docs/internal/): working on the code.

<script>document.title = "pwned"</script><img src=x onerror="document.title='pwned'">
[a link that must not run](javascript:document.title='pwned')

Licensed under the GNU AGPL, version 3 or later.
"""
MAIN_RS = "// the box's entry\nuse std::io;\n\nfn main() {\n    let x = \"<b>not bold</b>\";\n    println!(\"{x}\");\n}\n"
ENTRIES = [
    {"name": "docs", "path": "docs", "kind": "dir", "mode": "040000", "id": "1" * 40, "size": None},
    {"name": "src", "path": "src", "kind": "dir", "mode": "040000", "id": "2" * 40, "size": None},
    {"name": "Cargo.toml", "path": "Cargo.toml", "kind": "file", "mode": "100644", "id": "3" * 40, "size": 120},
    {"name": "README.md", "path": "README.md", "kind": "file", "mode": "100644", "id": "4" * 40, "size": len(README)},
]
LOG = [summary(C1, "Accounts design: item 3 names the role changes others make", "david", 3 * HOUR, [C2]),
       summary(C2, "proofs: accounts-core Cancel/Demote/Remove", "david", 5 * HOUR, [C3]),
       summary(C3, "users Worker: a cancel keeps a member's address", "david", DAY + HOUR)]


def blob(path, text):
    return {"ref": "main", "commit": C1, "path": path, "id": "5" * 40, "size": len(text), "binary": False, "truncated": False,
            "text": text, "language": None}


def api(path, q):
    hits = lambda rs: {"total": len(rs), "page": 1, "hits": [dict(r, score=1) for r in rs]}
    if path == "search/repos":
        words = q.get("q", "").lower().split()
        found = [r for r in REPOS if all(w in (r["name"] + " " + r["description"]).lower() for w in words)]
        return hits(sorted(found, key=lambda r: -r["stars" if q.get("sort") == "stars" else "updated"]))
    if path == "search/code":
        if "main" not in q.get("q", ""):
            return {"total": 0, "page": 1, "hits": []}
        return {"total": 1, "page": 1, "hits": [{"owner": "david", "repo": "commonty", "path": "src/main.rs", "ref": "main", "score": 1,
                                                 "lines": [{"number": 4, "text": "fn main() {", "ranges": [[3, 7]]}]}]}
    parts = path.split("/")
    if path == "home":
        return {"total": len(REPOS), "recent": REPOS[:3], "starred": [REPOS[2], REPOS[0]], "topics": [{"name": "nixos", "repos": 1}], "members": [{"name": "david", "repos": 2}, {"name": "ann", "repos": 1}]}
    if path == "users/david/stars":
        return [REPOS[2]]
    if parts[0] == "users" and parts[-1] == "stars":
        return []
    if parts[0] == "users" and len(parts) == 3:
        return [r for r in REPOS if r["owner"] == parts[1]]
    if parts[0] != "repos" or len(parts) < 3:
        return None
    r = next((r for r in REPOS if r["owner"] == parts[1] and r["name"] == parts[2]), None)
    if r is None:
        return None
    rest = "/".join(parts[3:])
    at = q.get("path", "")
    if rest == "":
        return dict(r, takes=TAKES, openIssues=1, openPulls=1)
    if rest == "issues":
        items = [t for t in (ISSUE, PULL) if t["kind"] == q.get("kind")] if q.get("state") == "open" else []
        return {"open": 1, "closed": 0, "items": items, "page": 1, "pages": 1, "takes": TAKES}
    if rest == "issues/1":
        return dict(ISSUE, takes=TAKES, body="Nothing at all.", edited=False, checks=[], reviews=[], revisions=[], comments=[
            {"id": "c1", "author": "sam", "time": NOW - HOUR, "text": "Here too <img src=x onerror=alert(1)>", "edited": False, "hidden": 0}])
    if rest == "issues/2":
        return dict(PULL, takes=TAKES, body="", edited=False, comments=[], checks=[{"name": "test", "workflow": "ci.yml", "conclusion": "success"}],
                    revisions=[{"n": 1, "by": "ann", "head": C2, "time": NOW - HOUR}],
                    reviews=[{"author": "david", "verdict": "approve", "text": "Good", "rev": 1, "time": NOW, "current": True, "dismissed": False}])
    if rest == "issues/2/diff":
        one = {"path": "src/main.rs", "oldPath": None, "status": "modified", "additions": 1, "deletions": 0, "binary": False, "truncated": False,
               "hunks": [{"header": "@@ -1,1 +1,2 @@", "lines": [{"kind": "context", "old": 1, "new": 1, "text": "fn main() {"},
                                                                {"kind": "add", "old": None, "new": 2, "text": "say(\"<i>hello</i>\");"}]}]}
        return {"gone": False, "from": C3, "head": C2, "commits": [LOG[1]], "files": [one], "truncated": False}
    if rest == "blame":
        lines = MAIN_RS.splitlines()
        return {"commit": C1, "path": at, "lines": lines, "runs": [{"id": C2, "start": 1, "count": len(lines), "author": "david", "time": NOW - DAY, "summary": "Start <here>"}]}
    if rest == "contributors":
        return {"total": 1, "contributors": [{"name": "david", "commits": 3, "last": NOW - HOUR}]}
    if rest == "tags":
        return [{"name": "v1.0", "commit": LOG[2]}]
    if rest == "releases":
        return {"releases": [{"tag": "v1.0", "name": "First", "notes": "", "created": NOW - DAY, "prerelease": False,
                              "assets": [{"name": "box.img", "size": 9, "url": "/asset/box.img"}]}]}
    if rest == "branches":
        return [{"name": "main", "commit": LOG[0], "conflictOf": None}, {"name": "email", "commit": LOG[2], "conflictOf": None}]
    if rest == "tree":
        if at == "src":
            return {"ref": "main", "commit": C1, "path": "src", "entries": [
                {"name": "main.rs", "path": "src/main.rs", "kind": "file", "mode": "100644", "id": "6" * 40, "size": len(MAIN_RS)}]}
        if at == "docs":
            return {"ref": "main", "commit": C1, "path": "docs", "entries": []}
        return {"ref": "main", "commit": C1, "path": "", "entries": ENTRIES}
    if rest == "last":
        names = {"": [e["name"] for e in ENTRIES], "src": ["main.rs"]}.get(at, [])
        return {n: LOG[i % len(LOG)] for i, n in enumerate(names)}
    if rest == "paths":
        return ["Cargo.toml", "README.md", "src/main.rs"]
    if rest == "readme":
        return blob("README.md", README)
    if rest == "blob":
        return {"README.md": blob("README.md", README), "src/main.rs": blob("src/main.rs", MAIN_RS),
                "Cargo.toml": blob("Cargo.toml", "[package]\nname = \"commonty\"\n")}.get(at)
    if rest == "commits":
        return {"commits": LOG, "next": None}
    if parts[3] == "commit" and len(parts) == 5:
        c = next((c for c in LOG if c["id"] == parts[4]), None)
        if c is None:
            return None
        hunk = {"header": "@@ -1,3 +1,4 @@", "lines": [
            {"kind": "context", "old": 1, "new": 1, "text": "// the box's entry"},
            {"kind": "del", "old": 2, "new": None, "text": "use std::fs;"},
            {"kind": "add", "old": None, "new": 2, "text": "use std::io;"},
            {"kind": "add", "old": None, "new": 3, "text": "<img src=x onerror=alert(1)>"}]}
        return {"commit": dict(c, message=c["summary"] + "\n\nWhy it changed, at length."), "truncated": False,
                "files": [{"path": "src/main.rs", "oldPath": None, "status": "modified", "additions": 2, "deletions": 1,
                           "binary": False, "truncated": False, "hunks": [hunk]}]}
    if rest == "raw":
        return None
    return None


class Handler(BaseHTTPRequestHandler):
    def send(self, code, body, ctype, extra=()):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("X-Content-Type-Options", "nosniff")
        for k, v in extra:
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        url = urllib.parse.urlsplit(self.path)
        if url.path.endswith("/image"):
            self.send(200, b'<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><script>document.title = "pwned"</script></svg>', "image/svg+xml")
            return
        if url.path.startswith("/api/v1/"):
            q = {k: v[0] for k, v in urllib.parse.parse_qs(url.query).items()}
            found = api(urllib.parse.unquote(url.path[len("/api/v1/"):]), q)
            if found is None:
                self.send(404, b'{"error": "not found"}', "application/json")
            else:
                self.send(200, json.dumps(found).encode(), "application/json")
            return
        if url.path == "/asset/box.img":
            self.send(200, b"the image", "application/octet-stream")
            return
        if url.path.startswith("/_/"):
            rel = posixpath.normpath(urllib.parse.unquote(url.path[3:]))
            full = os.path.join(SITE, rel)
            if rel.startswith("..") or not os.path.isfile(full):
                self.send(404, b"not found", "text/plain")
                return
            self.send(200, open(full, "rb").read(), TYPES.get(os.path.splitext(full)[1], "application/octet-stream"))
            return
        page = open(os.path.join(SITE, "site", "git.html"), "rb").read()
        if url.query == "walk":
            page = page.replace(b"</body>", b'<script type="module" src="/_/walk.js"></script></body>')
        self.send(200, page, "text/html; charset=utf-8", [("Content-Security-Policy", CSP), ("Referrer-Policy", "no-referrer")])

    def log_message(self, *args):
        pass


ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
