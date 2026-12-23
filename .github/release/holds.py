#!/usr/bin/env python3
"""Holds of the release train, said out loud and capped
(docs/design/repository-ci.md, Layers). A day burning the free limits holds
Worker deploys and box OS releases back (budget.py). Anyone who can burn the
budget could hold them for ever, security fixes included, so every hold is
said in one open issue per kind, which mails the admins, and after CAP held
UTC days in a row the hold no longer holds: the train goes ahead and says so
in the issue. A run with room closes the issue. A box OS release is held the
same way while one of the fleet's own boxes does not report (`commonty alerts
up`): boxes of two releases would run side by side until it is back.

  holds.py held  --what workers|os|boxes --why TEXT   prints go=true|false
  holds.py clear --what workers|os|boxes

The count reads only comments from CAP days back (since=), and at most one
comment is written a UTC day, so it holds however long the issue is. Only this workflow's own comments count (github-actions[bot]); GITHUB_TOKEN
needs issues: write.
"""
import argparse
import datetime
import json
import os
import sys
import urllib.error
import urllib.request

REPO = "David-Bascom05/Commonty"
API = "https://api.github.com"
BOT = "github-actions[bot]"
# held UTC days in a row after which the train goes ahead anyway
CAP = 2
# for a box that does not report: two nights are held, the third goes ahead
CAPS = {"workers": CAP, "os": CAP, "boxes": 3}
BUDGET = "Release train: {what} held by Cloudflare's budget"
TITLES = {"workers": BUDGET, "os": BUDGET, "boxes": "Release train: os held, a box is not reporting"}


def held_days(comments, today):
    """Held UTC days in a row up to `today`, from this workflow's own hold
    comments (dates as YYYY-MM-DD). Pure, for the tests"""
    dates = {c["created_at"][:10] for c in comments if (c.get("user") or {}).get("login") == BOT and c.get("body", "").startswith("Held")}
    dates.add(today)
    day = datetime.date.fromisoformat(today)
    n = 0
    while day.isoformat() in dates:
        n += 1
        day -= datetime.timedelta(days=1)
    return n


def since(today, cap=CAP):
    """Where the comments that can matter begin: `cap` days before today, so the
    count never depends on how long the issue has been open"""
    start = datetime.date.fromisoformat(today) - datetime.timedelta(days=cap)
    return f"{start.isoformat()}T00:00:00Z"


def said_today(comments, today):
    """Whether this workflow already said today's hold: one comment a day"""
    return any((c.get("user") or {}).get("login") == BOT and c.get("body", "").startswith("Held")
               and c["created_at"][:10] == today for c in comments)


def decide(days, cap=CAP, unit="day"):
    """(go ahead?, what the issue says)"""
    if days >= cap:
        return True, f"Held {days} UTC days in a row: past the cap of {cap}, the train goes ahead regardless."
    if days == cap - 1:
        return False, f"Held, day {days} in a row: the train tries again, and goes ahead regardless the next {unit}."
    return False, f"Held, day {days} in a row: the train waits and tries again, and goes ahead regardless in {cap - days} {unit}s."


class GitHub:
    def __init__(self, token):
        self._token = token

    def call(self, method, path, body=None):
        request = urllib.request.Request(f"{API}/{path}", method=method, data=None if body is None else json.dumps(body).encode())
        request.add_header("Authorization", f"Bearer {self._token}")
        request.add_header("Accept", "application/vnd.github+json")
        request.add_header("User-Agent", "commonty-release-train")
        if body is not None:
            request.add_header("Content-Type", "application/json")
        with urllib.request.urlopen(request, timeout=60) as r:
            return json.load(r)


def body(what):
    if what == "boxes":
        return (
            "The release train holds the box OS release while one of the fleet's own boxes does not report. It asks "
            f"again each hour of the night. After two held nights in a row it goes ahead regardless. "
            "To release now: `commonty release --urgent` with the spare key (docs/internal/releases.md)."
        )
    return (
        f"The release train holds {what} while Cloudflare's free day is being burned "
        f"(.github/release/budget.py). After {CAP} held days in a row it goes ahead regardless. "
        "To deploy now, dispatch the release workflow with urgent: true (docs/internal/releases.md)."
    )


def issue(gh, what):
    title = TITLES[what].format(what=what)
    found = gh.call("GET", f"repos/{REPO}/issues?state=open&creator={urllib.request.quote(BOT)}&per_page=100")
    return next((i for i in found if i["title"] == title and "pull_request" not in i), None), title


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("mode", choices=["held", "clear"])
    p.add_argument("--what", choices=["workers", "os", "boxes"], required=True)
    p.add_argument("--why", default="")
    args = p.parse_args()
    token = os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN") or ""
    if not token:
        print("holds: no GitHub token", file=sys.stderr)
        sys.exit(1)
    gh = GitHub(token)
    cap = CAPS[args.what]
    found, title = issue(gh, args.what)
    run = f"{os.environ.get('GITHUB_SERVER_URL', 'https://github.com')}/{REPO}/actions/runs/{os.environ.get('GITHUB_RUN_ID', '')}"
    if args.mode == "clear":
        if found:
            gh.call("POST", f"repos/{REPO}/issues/{found['number']}/comments", {"body": f"The hold is over ({run})."})
            gh.call("PATCH", f"repos/{REPO}/issues/{found['number']}", {"state": "closed"})
        return
    today = datetime.datetime.now(datetime.timezone.utc).date().isoformat()
    if not found:
        found = gh.call("POST", f"repos/{REPO}/issues", {
            "title": title,
            "body": body(args.what),
        })
        comments = []
    else:
        comments, page = [], 1
        while True:
            got = gh.call("GET", f"repos/{REPO}/issues/{found['number']}/comments?since={since(today, cap)}&per_page=100&page={page}")
            comments += got
            if len(got) < 100:
                break
            page += 1
    days = held_days(comments, today)
    go, said = decide(days, cap, "night" if args.what == "boxes" else "day")
    # one comment a UTC day: the day's first hold says it, cap included
    if not said_today(comments, today):
        gh.call("POST", f"repos/{REPO}/issues/{found['number']}/comments", {"body": f"{said}\n\n{args.why}\n\n{run}"})
    print(f"::warning title=release train::{said} {args.why}")
    print(f"go={'true' if go else 'false'}")
    out = os.environ.get("GITHUB_OUTPUT")
    if out:
        with open(out, "a") as f:
            f.write(f"go={'true' if go else 'false'}\n")


if __name__ == "__main__":
    try:
        main()
    except urllib.error.URLError as e:
        print(f"holds: GitHub refused ({e}): the hold stands", file=sys.stderr)
        sys.exit(1)
