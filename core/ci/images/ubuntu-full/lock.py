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
import hashlib
import json
import os
import shutil
import subprocess
import sys
import urllib.parse

# bodies from these never come back the same, or need a credential
DYNAMIC_HOSTS = ("api.github.com", "ghcr.io", "pkg-containers.githubusercontent.com",
                 "release-assets.githubusercontent.com", "objects.githubusercontent.com",
                 "codeload.github.com")
SIGNED = ("sig=", "X-Amz-Signature", "token=", "Signature=", "Expires=", "se=")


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
    o = a.parse_args()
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
        all_flows = sorted(flows(d), key=lambda f: f["seq"])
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
            host = urllib.parse.urlsplit(first).hostname or ""
            plain = not any(n.lower() in ("authorization", "cookie") for n, _ in f["request_headers"])
            if (f["method"] == "GET" and f["status"] == 200 and f["body"] and f["size"] >= o.min_size and plain
                    and host not in DYNAMIC_HOSTS and not any(m in first for m in SIGNED)
                    and first.startswith("https://")):
                fetch.setdefault(f["body"], (f["size"], first))
        with open(os.path.join(bundle, f"index-{s}.json"), "w") as f:
            json.dump(index, f, sort_keys=True, separators=(",", ":"))
    if o.verify:
        for sha, (size, url) in sorted(fetch.items(), key=lambda x: x[1][1]):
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
        "fetch": sorted([[sha, size, url] for sha, (size, url) in fetch.items()], key=lambda x: x[2]),
        "bundle": None,
    }
    with open(os.path.join(o.out, "lock.json"), "w") as f:
        json.dump(lock, f, indent=0, separators=(",", ":"))
        f.write("\n")
    total = sum(size for size, _ in fetch.values())
    print(f"{len(fetch)} fetched ({total >> 20} MiB); bundle in {bundle}")


if __name__ == "__main__":
    main()
