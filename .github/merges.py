#!/usr/bin/env python3
"""Whether heads still merge with main as it is now, in seconds: nothing is
checked out, built or changed, and a head that ran green long ago is told
before a group is cut with it.
  merges.py               every open pull request to main that is no draft
  merges.py 1919 2002 ..  these, a draft too
Exits 1 when one does not merge, naming the files. Tests: .github/tests/test_merges.py"""
import json
import os
import subprocess
import sys

REPO = os.environ.get("GITHUB_REPOSITORY", "David-Bascom05/Commonty")


def git(*args, ok=(0,)):
    r = subprocess.run(["git", *args], capture_output=True, text=True)
    if r.returncode not in ok:
        raise SystemExit(f"git {args[0]}: {r.stderr.strip()}")
    return r


def ready():
    """The open pull requests to main that are no drafts, as GitHub lists them"""
    r = subprocess.run(["gh", "api", "--paginate", f"repos/{REPO}/pulls?state=open&base=main&per_page=100", "--jq", ".[] | select(.draft | not) | .number"],
                       capture_output=True, text=True)
    if r.returncode:
        raise SystemExit(f"GitHub did not list the pull requests: {r.stderr.strip()}")
    return [int(n) for n in r.stdout.split()]


def heads(numbers):
    """{pull request: the commit at its head}"""
    out = {int(ref.split("/")[2]): sha for sha, ref in
           (line.split() for line in git("ls-remote", "origin", *(f"refs/pull/{n}/head" for n in numbers)).stdout.splitlines())}
    if missing := [n for n in numbers if n not in out]:
        raise SystemExit(f"no such pull request: {missing}")
    return {n: out[n] for n in numbers}


def conflicts(main, head):
    """The files main and a head do not merge in, as GitHub's own merge would find them"""
    r = git("merge-tree", "--write-tree", "--name-only", "--no-messages", main, head, ok=(0, 1))
    if not r.stdout:  # git ends the same for a commit it does not have
        raise SystemExit(f"git merge-tree: {r.stderr.strip()}")
    # some have no file to name, such as a folder moved two ways
    return (r.stdout.splitlines()[1:] or ["(git names no file)"]) if r.returncode else []


def main(numbers):
    found = heads(numbers or ready())
    # main last, so that it is never older than a head's list
    git("fetch", "-q", "--no-tags", "--no-write-fetch-head", "origin", *found.values(), "+refs/heads/main:refs/remotes/origin/main")
    base = git("rev-parse", "origin/main").stdout.strip()
    said = {n: conflicts(base, head) for n, head in found.items()}
    bad = {n: files for n, files in said.items() if files}
    for n, files in bad.items():
        print(f"#{n} {found[n]} no longer merges with main, in: {', '.join(files)}")
    print(f"{len(said) - len(bad)} of {len(said)} merge with main {base}" + (": " + " ".join(f"#{n}" for n in said if n not in bad) if bad else ""))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main([int(a.lstrip("#")) for a in sys.argv[1:]]))
