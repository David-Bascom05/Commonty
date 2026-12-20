#!/usr/bin/env python3
"""Whether tonight's box OS release goes out (docs/internal/releases.md, The
release train). Writes release=true|false and why to $GITHUB_OUTPUT (or stdout).

It does not, and says why, when:
- a release went out under --every hours ago (one a night by default);
- the release in force names a commit this checkout does not have;
- the boxes on the release in force do not trust the signing key: its commit's
  fleet.json releaseKeys lacks it (a release signed with the spare key must
  carry the new key first; said as a warning);
- nothing boxes run changed: each box's system at <rev> is the one released,
  both evaluated with the commit id the system records left out.

  boxes.py plan --rev <rev> --key-pub <file> [--every HOURS]

Signatures are checked by `commonty release` itself, which counts on from the
release in force only once it has verified it; this only decides whether to.
"""
import argparse
import json
import os
import subprocess
import sys
import time
import urllib.request

SOURCE = "https://github.com/David-Bascom05/Commonty/releases"
# the commit a system records (flake.nix configurationRevision) changes every
# toplevel; it is left out so only what boxes run is compared
APPLY = (
    "cs: builtins.mapAttrs (_: c: (c.extendModules { modules = [ ({ lib, ... }: "
    "{ system.configurationRevision = lib.mkForce null; }) ]; }).config.system.build.toplevel.outPath) cs"
)


class Refused(Exception):
    pass


def fetch(url):
    request = urllib.request.Request(f"{url}?fresh={time.time_ns()}", headers={"Cache-Control": "no-cache", "User-Agent": "commonty-release-train"})
    with urllib.request.urlopen(request, timeout=60) as r:
        return json.load(r)


def in_force():
    index = fetch(f"{SOURCE}/download/index/os.json")
    if index.get("kind") != "os" or not isinstance(index.get("counter"), int):
        raise Refused("the published index is not an OS index")
    release = fetch(f"{SOURCE}/download/v0.{index['counter']}/release.json")
    if release.get("counter") != index["counter"]:
        raise Refused("the index and the release it names disagree")
    return release


def git(repo, *args):
    return subprocess.run(["git", "-C", repo, *args], capture_output=True, text=True, check=True).stdout


def systems(repo, ref):
    flake = "." if ref is None else f"git+file://{os.path.abspath(repo)}?rev={ref}"
    out = subprocess.run(
        ["nix", "eval", "--json", f"{flake}#nixosConfigurations", "--apply", APPLY],
        cwd=repo, capture_output=True, text=True,
    )
    if out.returncode != 0:
        sys.stderr.write(out.stderr[-4000:])
        raise Refused(f"the boxes at {ref or 'the checkout'} do not evaluate")
    return json.loads(out.stdout)


def decide(release, now, every, trusted, ours_then, ours_now):
    """(release?, why) from what is known; pure, for the tests"""
    age = now - release["created"]
    if age < every * 3600:
        return False, f"release {release['counter']} went out {age // 3600} h ago (one each {every} h)"
    if not trusted:
        # said, not failed on, each night until the spare key's release carries the key
        return False, (
            f"boxes on release {release['counter']} do not trust the CD key yet: publish one release "
            "signed with the spare key from a commit whose fleet.json has it (docs/internal/releases.md)"
        )
    if set(ours_now) != set(release["boxes"]):
        return True, f"the boxes changed: {sorted(ours_now)} (released: {sorted(release['boxes'])})"
    if ours_then == ours_now:
        return False, f"nothing boxes run changed since release {release['counter']}"
    changed = sorted(b for b in ours_now if ours_now[b] != ours_then.get(b))
    return True, f"changed since release {release['counter']}: {', '.join(changed)}"


def plan(args):
    release = in_force()
    with open(args.key_pub) as f:
        key = " ".join(f.read().split()[:2])
    try:
        git(args.repo, "cat-file", "-e", f"{release['rev']}^{{commit}}")
    except subprocess.CalledProcessError:
        raise Refused(f"release {release['counter']} names {release['rev']}, which this checkout lacks") from None
    if release["rev"] != args.rev and subprocess.run(
        ["git", "-C", args.repo, "merge-base", "--is-ancestor", args.rev, release["rev"]]
    ).returncode == 0:
        return False, f"release {release['counter']} is of {release['rev']}, which comes after {args.rev}"
    then = json.loads(git(args.repo, "show", f"{release['rev']}:fleet/fleet.json"))
    trusted = any(" ".join(k.split()[:2]) == key for k in then.get("releaseKeys", []))
    now = int(time.time())
    if now - release["created"] < args.every * 3600:
        return decide(release, now, args.every, trusted, {}, {})
    ours_now = systems(args.repo, None)
    ours_then = systems(args.repo, release["rev"])
    return decide(release, now, args.every, trusted, ours_then, ours_now)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("mode", choices=["plan"])
    p.add_argument("--rev", required=True)
    p.add_argument("--key-pub", required=True)
    p.add_argument("--every", type=int, default=20)
    p.add_argument("--repo", default=".")
    args = p.parse_args()
    head = git(args.repo, "rev-parse", "HEAD").strip()
    if head != args.rev:
        raise Refused(f"the checkout is at {head}, not {args.rev}")
    go, why = plan(args)
    print(f"release={'true' if go else 'false'}: {why}")
    if "do not trust the CD key" in why and os.environ.get("GITHUB_ACTIONS"):
        print(f"::warning title=release train::{why}")
    out = os.environ.get("GITHUB_OUTPUT")
    if out:
        with open(out, "a") as f:
            f.write(f"release={'true' if go else 'false'}\n")


if __name__ == "__main__":
    try:
        main()
    except Refused as e:
        print(f"boxes.py: {e}", file=sys.stderr)
        sys.exit(1)
