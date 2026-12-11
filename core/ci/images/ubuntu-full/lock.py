#!/usr/bin/env python3
# From a recording (record.sh) to the lock the build replays:
#   lock.json      each stage's guest clock; every large response body that
#                  a plain GET of its first URL gives again (fetched by the
#                  build from there, checked by SHA-256); the bundle's pin
#   <out>/bundle/  everything else: each stage's index (request -> the
#                  responses, in order) and the bodies no plain GET gives
#                  back (API answers, signed links, git packs, ...); packed
#                  as bundle.tar.zst, published, pinned in lock.json
#   lock.py <recording> <out> [--verify] [--min-size BYTES]
import argparse
import datetime
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import urllib.parse

# A body is fetched again only from where the same URL always gives the
# same bytes: a dated snapshot, a versioned file, a content address. The
# rest (moving links like aka.ms or .../latest/..., indexes, API answers,
# signed links) goes in the bundle.
IMMUTABLE = [re.compile(p) for p in (
    r"^https://snapshot\.ubuntu\.com/ubuntu/\d{8}T\d{6}Z/",
    r"^https://github\.com/[^/]+/[^/]+/releases/download/(?!latest/)[^/]+/",
    r"^https://packages\.microsoft\.com/.*/pool/",
    r"^https://files\.pythonhosted\.org/packages/",
    r"^https://registry\.npmjs\.org/.+/-/.+\.tgz$",
    r"^https://static\.crates\.io/crates/",
    r"^https://(rubygems\.org|index\.rubygems\.org)/(gems|downloads)/.+\.gem$",
    r"^https://www\.powershellgallery\.com/api/v2/package/[^/]+/\d[^/]*$",
    r"^https://nodejs\.org/dist/v\d",
    r"^https://(go\.dev|dl\.google\.com)/(dl|go)/go\d",
    r"^https://static\.rust-lang\.org/(dist|rustup/archive)/\d",
    r"^https://downloads\.haskell\.org/",
    r"^https://dl\.google\.com/android/repository/.+\d",
    r"^https://dl\.k8s\.io/release/v\d",
    r"^https://releases\.hashicorp\.com/[^/]+/\d",
    r"^https://packages\.adoptium\.net/artifactory/deb/pool/",
    r"^https://download\.docker\.com/linux/ubuntu/dists/[^/]+/pool/",
    r"^https://dl\.yarnpkg\.com/debian/pool/",
    r"^https://ppa\.launchpadcontent\.net/.+/pool/",
    r"^https://apt\.postgresql\.org/pub/repos/apt/pool/",
    r"^https://repo\.mongodb\.org/apt/.+/pool/",
    r"^https://(dl\.google\.com/linux/chrome|packages\.mozilla\.org)/.+/pool/",
    r"^https://julialang-s3\.julialang\.org/bin/linux/x64/\d",
    r"^https://download\.swift\.org/swift-\d",
    r"^https://builds\.dotnet\.microsoft\.com/dotnet/[^/]+/\d",
    r"^https://releases\.bazel\.build/\d",
    r"^https://get\.pulumi\.com/releases/sdk/pulumi-v\d",
    r"^https://snapshot\.ppa\.launchpadcontent\.net/.+/\d{8}T\d{6}Z/",
    r"^https://packages\.cloud\.google\.com/apt/pool/",
    r"^https://storage\.googleapis\.com/chrome-for-testing-public/\d",
    r"^https://www\.googleapis\.com/download/storage/v1/b/chromium-browser-snapshots/o/Linux_x64%2F\d+%2F",
)]
# the Ubuntu archive's own files, at the snapshot instead (same bytes; the
# archive drops them, the snapshot keeps them)
ARCHIVE = re.compile(r"^https?://(archive|security|azure\.archive)\.ubuntu\.com/ubuntu/((pool/|dists/.*/by-hash/).*)$")
SNAPSHOT = "https://snapshot.ubuntu.com/ubuntu/{}/{}"
# a registry blob is named by its digest: fetched again with an anonymous pull token
OCI_BLOB = re.compile(r"^https://(ghcr\.io|registry-1\.docker\.io|mcr\.microsoft\.com)/v2/(.+)/blobs/sha256:([0-9a-f]{64})$")


def flows(stage_dir):
    with open(os.path.join(stage_dir, "record", "flows.jsonl")) as f:
        for line in f:
            yield json.loads(line)


def origin(url, redirects):
    seen = set()
    while url in redirects and url not in seen:
        seen.add(url)
        url = redirects[url]
    return url


def main():
    a = argparse.ArgumentParser()
    a.add_argument("recording")
    a.add_argument("out")
    a.add_argument("--verify", action="store_true", help="download each fetched URL again and compare")
    a.add_argument("--min-size", type=int, default=1 << 20)
    a.add_argument("--drop", help="a file of URL patterns never kept: the OS's own traffic (its device tickets, telemetry)")
    a.add_argument("--immutable", help="a file of more URL patterns that always give the same bytes (another OS's sources)")
    a.add_argument("--name", default="ubuntu-full", help="the image's name: <name>-bundle.tar.zst")
    o = a.parse_args()
    patterns = lambda f: [re.compile(l.strip()) for l in open(f) if l.strip() and not l.startswith("#")]
    drop = patterns(o.drop) if o.drop else []
    if o.immutable:
        IMMUTABLE.extend(patterns(o.immutable))
    stages = sorted(int(d.split("-")[1]) for d in os.listdir(o.recording) if d.startswith("stage-"))
    bundle = os.path.join(o.out, "bundle")
    os.makedirs(os.path.join(bundle, "blobs"), exist_ok=True)
    blobdirs = {}
    times, fetch, bodies = {}, {}, {}
    for s in stages:
        d = os.path.join(o.recording, f"stage-{s}")
        times[str(s)] = int(open(os.path.join(d, "time")).read().strip())
        blobdirs[s] = os.path.join(d, "record", "blobs")
        index, redirects = {}, {}
        all_flows = sorted((f for f in flows(d) if not any(p.match(f["url"]) for p in drop)), key=lambda f: f["seq"])
        for f in all_flows:
            loc = next((v for n, v in f["headers"] if n.lower() == "location"), None)
            if 300 <= f["status"] < 400 and loc and f["method"] == "GET":
                redirects[urllib.parse.urljoin(f["url"], loc)] = f["url"]
        for f in all_flows:
            index.setdefault(f["key"], []).append(
                {"status": f["status"], "reason": f["reason"], "headers": f["headers"], "body": f["body"]})
            if f["body"]:
                bodies.setdefault(f["body"], (s, f["size"]))
            if f["request_body"]:
                bodies.setdefault(f["request_body"], (s, None))
            first = origin(f["url"], redirects)
            # a moving link: the file it led to, if that one stands still
            if not any(p.match(first) for p in IMMUTABLE) and any(p.match(f["url"]) for p in IMMUTABLE):
                first = f["url"]
            archive = ARCHIVE.match(first)
            if archive:
                # the snapshot of the moment it was fetched has it
                moment = datetime.datetime.fromtimestamp(f["time"], datetime.timezone.utc)
                first = SNAPSHOT.format(moment.strftime("%Y%m%dT%H%M%SZ"), archive.group(2))
            blob = OCI_BLOB.match(first)
            if f["method"] == "GET" and f["status"] == 200 and blob and blob.group(3) == f["body"]:
                fetch.setdefault(f["body"], (f["size"], first, "oci"))
                continue
            if (f["method"] == "GET" and f["status"] == 200 and f["body"] and f["size"] >= o.min_size
                    and any(p.match(first) for p in IMMUTABLE)):
                fetch.setdefault(f["body"], (f["size"], first, "url"))
        with open(os.path.join(bundle, f"index-{s}.json"), "w") as f:
            json.dump(index, f, sort_keys=True, separators=(",", ":"))
    if o.verify:
        for sha, (size, url, kind) in sorted(fetch.items(), key=lambda x: x[1][1]):
            if kind != "url":
                continue
            got = subprocess.run(["sh", "-c", 'curl -sSfL --retry 3 "$1" | sha256sum', "-", url],
                                 capture_output=True, text=True)
            if got.returncode or got.stdout.split()[0] != sha:
                print("not the same again, bundled:", url, file=sys.stderr)
                del fetch[sha]
    for sha, (s, _) in bodies.items():
        if sha in fetch:
            continue
        src = next(p for p in (os.path.join(blobdirs[x], sha) for x in stages) if os.path.exists(p))
        dst = os.path.join(bundle, "blobs", sha)
        if not os.path.exists(dst):
            shutil.copyfile(src, dst)
    lock = {
        "time": times,
        "fetch": sorted([[sha, size, url, kind] for sha, (size, url, kind) in fetch.items()], key=lambda x: x[2]),
        "bundle": None,
    }
    # one download a line, so a moved pin reads as a diff
    with open(os.path.join(o.out, "lock.json"), "w") as f:
        f.write('{\n"time": %s,\n"bundle": %s,\n"fetch": [\n' % (json.dumps(times, sort_keys=True), json.dumps(lock["bundle"])))
        f.write(",\n".join(json.dumps(x) for x in lock["fetch"]))
        f.write("\n]\n}\n")
    # the bundle, packed the same way every time
    subprocess.run(["sh", "-c", 'tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner -C "$1" -cf - . '
                    '| zstd -q -19 -T0 > "$2"', "-", bundle, os.path.join(o.out, f"{o.name}-bundle.tar.zst")], check=True)
    total = sum(v[0] for v in fetch.values())
    print(f"{len(fetch)} fetched ({total >> 20} MiB); bundle in {bundle}")


if __name__ == "__main__":
    main()
