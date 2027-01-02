#!/usr/bin/env python3
"""The release gate (docs/design/repository-ci.md, The gate): a commit is released only
when it is on main and the newest complete run of each of the six workflows at
exactly that commit passed. A complete run is one started by hand on main
without a base: it asks for every test, and leaves out only what already
passed on the same inputs (.github/changes.py).

  gate.py start [--app]        start what main's head still needs for a release:
                               the six workflows, and with --app its packages
  gate.py check <rev>          exit 0 when <rev> passed; says why not
  gate.py newest [--depth N]   the newest commit on main that passed, or nothing

GH_TOKEN (or GITHUB_TOKEN) authenticates, else `gh auth token`. This file
stays one file: the nightly install runs it alone (app/nightly/install.sh).
core/cli/src/releases/checks.rs is the same rule, asked before signing.
"""
import argparse
import base64
import json
import os
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request

REPO = "David-Bascom05/Commonty"
# a test answers for GitHub on its own loopback address, never anywhere else
API = os.environ.get("COMMONTY_GITHUB_API", "https://api.github.com")
if not (API == "https://api.github.com" or re.fullmatch(r"http://127\.0\.0\.1:\d+", API)):
    sys.exit("COMMONTY_GITHUB_API may only name http://127.0.0.1:<port>")
WORKFLOWS = ["app", "os", "proofs", "deps", "storage", "vm"]
PLATFORMS = ["linux-x86_64", "windows-x86_64", "darwin-aarch64", "darwin-x86_64"]
FULL = re.compile(r"^[0-9a-f]{40}$")


class Refused(Exception):
    pass


# What the jobs of one attempt of a run say (the merge queue, .github/queue.py):
# unread; clean; "no machine", when the only failures are jobs GitHub never
# gave a runner and the gate job that reports them, which is no result; failed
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


def complete(run, name, rev, title=None):
    """Whether a run is one of this workflow started by hand on main at rev, without a base"""
    return (run.get("path") == f".github/workflows/{name}.yml"
            and run.get("head_sha") == rev
            and run.get("event") == "workflow_dispatch"
            and run.get("head_branch") == "main"
            and run.get("display_title") == (title or name)
            and (run.get("head_repository") or {}).get("full_name") == REPO)


def newest_run(runs, name, rev, title=None):
    return max((r for r in runs if complete(r, name, rev, title)), key=lambda r: r["run_number"], default=None)


def state(run):
    if run is None:
        return "no complete run"
    return run.get("conclusion") if run.get("status") == "completed" else run.get("status")


def facts(gh, rev):
    repo = f"repos/{REPO}"
    branch = gh.get(f"{repo}/branches/main")
    return {
        "branch": branch,
        "tags": gh.get(f"{repo}/git/matching-refs/tags/main"),
        "compared": gh.get(f"{repo}/compare/{rev}...{branch['commit']['sha']}?per_page=1"),
        "runs": gh.listed(f"{repo}/actions/runs?head_sha={rev}&event=workflow_dispatch", "workflow_runs"),
    }


def refused(f, rev):
    """What no run can mend; None when there is nothing"""
    if any(t.get("ref") == "refs/tags/main" for t in f["tags"]):
        return "a tag named main exists: main is ambiguous"
    if f["compared"].get("status") not in ("identical", "ahead"):
        return f"{rev} is not on main ({f['compared'].get('status')})"
    rsc = (f["branch"].get("protection") or {}).get("required_status_checks") or {}
    if not f["branch"].get("protected") or not (rsc.get("contexts") or rsc.get("checks")):
        return "main's protection requires no check"
    return None


def judge(f, rev):
    """None when rev passed; else why not"""
    why = refused(f, rev)
    if why:
        return why
    wrong = [f"{w}: {state(newest_run(f['runs'], w, rev))}" for w in WORKFLOWS]
    wrong = [w for w in wrong if not w.endswith(": success")]
    return f"{rev} has not passed: {', '.join(wrong)} (start what is missing: .github/release/gate.py start)" if wrong else None


def check(gh, rev):
    if not FULL.match(rev or ""):
        raise Refused(f"{rev!r} is not a full commit id")
    return judge(facts(gh, rev), rev)


def newest(gh, depth):
    """The newest of main's last `depth` first-parent commits that passed"""
    for c in gh.get(f"repos/{REPO}/commits?sha=main&per_page={depth}"):
        why = check(gh, c["sha"])
        if why is None:
            return c["sha"]
        print(f"skip {c['sha'][:12]}: {why}", file=sys.stderr)
    return None


def to_start(f, rev, app):
    """The runs rev still needs, as gh's arguments: none that passed or is going"""
    wanted = [([f"{w}.yml"], w, None) for w in WORKFLOWS]
    if app:
        wanted += [(["package.yml", "-f", f"platform={p}"], "package", f"package {p}") for p in PLATFORMS]
    done = ("success", "queued", "in_progress", "waiting", "pending", "requested")
    return [args for args, name, title in wanted if state(newest_run(f["runs"], name, rev, title)) not in done]


def app_tag(version):
    """0.14.0 is released as app-v0.14, its patch 0.14.3 as app-v0.14.3"""
    if not re.fullmatch(r"0\.[1-9]\d*\.(0|[1-9]\d*)", version):
        raise Refused(f"the app's version {version} is not 0.N.0, nor a patch 0.N.P")
    return f"app-v{version.removesuffix('.0')}"


def start(gh, app):
    rev = gh.get(f"repos/{REPO}/branches/main")["commit"]["sha"]
    f = facts(gh, rev)
    why = refused(f, rev)
    if why:
        raise Refused(why)
    if app:
        conf = gh.get(f"repos/{REPO}/contents/app/tauri/tauri.conf.json?ref={rev}")
        version = json.loads(base64.b64decode(conf["content"]))["version"]
        tag = app_tag(version)
        if any(t.get("ref") == f"refs/tags/{tag}" for t in gh.get(f"repos/{REPO}/git/matching-refs/tags/{tag}")):
            raise Refused(f"{tag} exists: raise the app's version first")
        print(f"the app's version: {version}")
    for args in to_start(f, rev, app):
        subprocess.run(["gh", "workflow", "run", *args, "-R", REPO, "--ref", "main"], check=True)
    print(f"{rev}: everything it needs is started or done; then: gate.py check {rev}")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="mode", required=True)
    sub.add_parser("start").add_argument("--app", action="store_true")
    sub.add_parser("check").add_argument("rev")
    sub.add_parser("newest").add_argument("--depth", type=int, default=20)
    args = p.parse_args()
    gh = GitHub(token())
    if args.mode == "start":
        start(gh, args.app)
    elif args.mode == "check":
        why = check(gh, args.rev)
        if why:
            print(why, file=sys.stderr)
            sys.exit(1)
        print(f"{args.rev}: every workflow's complete run passed")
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
