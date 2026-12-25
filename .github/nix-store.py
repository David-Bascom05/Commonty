#!/usr/bin/env python3
# What the VM tests' jobs built, kept for the next ones: a Nix binary cache in
# GitHub's own container registry (docs/design/ci.md, VM tests). A store path
# is a tag, named by the hash of all that went into it; the manifest carries
# its narinfo, whose hash Nix holds the file to. Only a job of this repository
# may write (packages: write; a fork's pull request is never given that), and
# nothing that ships reads it.
#   nix-store.py serve <port>   the cache as Nix asks for it, on localhost
#   nix-store.py push           what this machine built, and what it took marked as in use
#   nix-store.py clean          out with what no run used for two weeks, and what is over the cap
# Tests: .github/tests/test_nix_store.py
import base64
import concurrent.futures
import hashlib
import http.client
import http.server
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request

REGISTRY = "https://ghcr.io"
NIXPKGS = "cache.nixos.org-1:"
EMPTY = b"{}"
MANIFEST = "application/vnd.oci.image.manifest.v1+json"
# a used entry is dated again once a week, so none in use is ever two weeks old
WEEK = 7 * 86400
CAP = 30 * 10**9


def digest(data):
    return "sha256:" + hashlib.sha256(data).hexdigest()


class Stay(urllib.request.HTTPRedirectHandler):
    """The address the answer names, not what lies there: the token is not for it"""

    def redirect_request(self, *_):
        return None


class Registry:
    def __init__(self, name, token, url=REGISTRY):
        self.name, self.token, self.url = name.lower(), token, url
        self.lock, self.bearer, self.until = threading.Lock(), "", 0.0
        self.open = urllib.request.build_opener(Stay).open

    def pass_(self):
        with self.lock:
            if time.time() > self.until:
                ask = urllib.request.Request(f"{self.url}/token?service=ghcr.io&scope=repository:{self.name}:pull,push" if self.token
                                             else f"{self.url}/token?service=ghcr.io&scope=repository:{self.name}:pull")
                if self.token:
                    ask.add_header("Authorization", "Basic " + base64.b64encode(f"ci:{self.token}".encode()).decode())
                with self.open(ask, timeout=30) as r:
                    self.bearer = json.load(r)["token"]
                self.until = time.time() + 120
            return self.bearer

    def ask(self, method, path, data=None, size=None, **headers):
        """(status, headers, body); a server's fault or a lost line is asked again"""
        url = path if path.startswith("http") else f"{self.url}/v2/{self.name}/{path}"
        for wait in (1, 4, 15, None):
            body = open(data, "rb") if isinstance(data, str) else data
            more = {k.replace("_", "-"): v for k, v in headers.items()}
            if size is not None:
                more["Content-Length"] = str(size)
            try:
                with self.open(urllib.request.Request(url, data=body, method=method, headers={"Authorization": f"Bearer {self.pass_()}", **more}), timeout=600) as r:
                    return r.status, r.headers, r.read()
            except urllib.error.HTTPError as e:
                if wait is None or (e.code < 500 and e.code != 429):
                    return e.code, e.headers, e.read()
            except (OSError, http.client.HTTPException):
                if wait is None:
                    raise
            finally:
                if isinstance(data, str):
                    body.close()
            time.sleep(wait)
        raise AssertionError

    def blob(self, what, data, size):
        code, _, _ = self.ask("HEAD", f"blobs/{what}")
        if code == 200:
            return
        code, headers, body = self.ask("POST", "blobs/uploads/", b"")
        if code != 202:
            raise RuntimeError(f"no upload: {code} {body[:200]!r}")
        at = headers["Location"]
        at = at if at.startswith("http") else self.url + at
        code, _, body = self.ask("PUT", f"{at}{'&' if '?' in at else '?'}digest={what}", data, size, Content_Type="application/octet-stream")
        if code != 201:
            raise RuntimeError(f"not taken: {code} {body[:200]!r}")

    def entry(self, tag):
        code, _, body = self.ask("GET", f"manifests/{tag}", Accept=MANIFEST)
        return json.loads(body) if code == 200 else None

    def name_(self, tag, narinfo, what, size):
        text = json.dumps({
            "schemaVersion": 2, "mediaType": MANIFEST,
            "config": {"mediaType": "application/vnd.oci.empty.v1+json", "digest": digest(EMPTY), "size": len(EMPTY)},
            "layers": [{"mediaType": "application/zstd", "digest": what, "size": size}],
            "annotations": {"narinfo": narinfo, "used": str(int(time.time()))},
        }).encode()
        code, _, body = self.ask("PUT", f"manifests/{tag}", text, Content_Type=MANIFEST)
        if code != 201:
            raise RuntimeError(f"not named: {code} {body[:200]!r}")


def answers(registry):
    class Answer(http.server.BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *_):
            pass

        def say(self, code, body=b"", **headers):
            self.send_response(code)
            for k, v in {**headers, "Content-Length": str(len(body))}.items():
                self.send_header(k, v)
            self.end_headers()
            if self.command != "HEAD":
                self.wfile.write(body)

        def do_GET(self):
            what = self.path.lstrip("/")
            if what == "nix-cache-info":
                # asked after nixpkgs' own (40)
                return self.say(200, b"StoreDir: /nix/store\nWantMassQuery: 1\nPriority: 50\n")
            try:
                if what.endswith(".narinfo"):
                    found = registry.entry(what.removesuffix(".narinfo"))
                    return self.say(200, found["annotations"]["narinfo"].encode()) if found else self.say(404)
                if what.startswith("nar/"):
                    code, headers, _ = registry.ask("GET", "blobs/sha256:" + what.removeprefix("nar/").removesuffix(".nar.zst"))
                    return self.say(302, Location=headers["Location"]) if code in (302, 307) else self.say(404)
            except (OSError, http.client.HTTPException, KeyError) as e:
                print(f"{what}: {e}", file=sys.stderr, flush=True)
            return self.say(404)

        do_HEAD = do_GET

    return Answer


def ours(paths):
    """Of `nix path-info --all --json`, what was built, here or by an earlier
    run: nothing nixpkgs' cache has signed, no source and no derivation"""
    return {p: i for p, i in paths.items() if not p.endswith(".drv") and i.get("deriver")
            and not any(s.startswith(NIXPKGS) for s in i.get("signatures") or [])}


def asked_for(paths):
    """Without what Nix never looks for in a cache: the small files it always
    writes itself (allowSubstitutes)"""
    shown = {}
    drvs = sorted({i["deriver"] for i in paths.values()})
    for at in range(0, len(drvs), 500):
        got = json.loads(subprocess.run(["nix", "derivation", "show", *drvs[at:at + 500]], check=True, stdout=subprocess.PIPE).stdout)
        shown.update({os.path.basename(d): v for d, v in got.get("derivations", got).items()})
    small = {d for d, v in shown.items() if "allowSubstitutes" in v["env"] and v["env"]["allowSubstitutes"] != "1"}
    return {p: i for p, i in paths.items() if os.path.basename(i["deriver"]) not in small}


def narinfo(path, info, file_hash, file_size):
    names = " ".join(sorted(os.path.basename(r) for r in info["references"]))
    return (f"StorePath: {path}\nURL: nar/{file_hash}.nar.zst\nCompression: zstd\nFileHash: sha256:{file_hash}\nFileSize: {file_size}\n"
            f"NarHash: {info['narHash']}\nNarSize: {info['narSize']}\nReferences: {names}\nDeriver: {os.path.basename(info['deriver'])}\n")


def push(registry):
    got = json.loads(subprocess.run(["nix", "path-info", "--all", "--json"], check=True, stdout=subprocess.PIPE).stdout)
    # a path taken from here has no derivation on this machine
    built = ours(got if isinstance(got, dict) else {i["path"]: i for i in got})
    found = {p: i for p, i in built.items() if not os.path.exists(i["deriver"])}
    found |= asked_for({p: i for p, i in built.items() if p not in found})
    registry.blob(digest(EMPTY), EMPTY, len(EMPTY))
    done, bytes_ = [], []

    def one(path):
        tag = os.path.basename(path)[:32]
        if old := registry.entry(tag):
            if time.time() - int(old["annotations"]["used"]) > WEEK:
                layer = old["layers"][0]
                registry.name_(tag, old["annotations"]["narinfo"], layer["digest"], layer["size"])
            return
        with tempfile.NamedTemporaryFile(dir=os.environ.get("RUNNER_TEMP")) as f:
            dump = subprocess.Popen(["nix-store", "--dump", path], stdout=subprocess.PIPE)
            subprocess.run(["zstd", "-q", "-3", "-T0"], stdin=dump.stdout, stdout=f, check=True)
            if dump.wait():
                raise RuntimeError(f"{path} was not read")
            with open(f.name, "rb") as g:
                sha = hashlib.file_digest(g, "sha256").hexdigest()
            size = os.path.getsize(f.name)
            registry.blob(f"sha256:{sha}", f.name, size)
            registry.name_(tag, narinfo(path, found[path], sha, size), f"sha256:{sha}", size)
        done.append(path)
        bytes_.append(size)

    with concurrent.futures.ThreadPoolExecutor(16) as pool:
        list(pool.map(one, found))
    print(f"{len(found)} paths of our own here, {len(done)} new ones kept, {sum(bytes_) / 1e6:.0f} MB")


def stale(entries, now):
    """Of (id, used, size), the ids to delete: two weeks unused, then the
    longest unused until the rest fits the cap"""
    out, kept = [], 0
    for id_, used, size in sorted(entries, key=lambda e: -e[1]):
        kept += size
        if now - used > 2 * WEEK or kept > CAP:
            out.append(id_)
    return out


def clean(registry, api="https://api.github.com"):
    owner, name = registry.name.split("/", 1)
    at = f"{api}/users/{owner}/packages/container/{name.replace('/', '%2F')}/versions"

    def github(method, url):
        ask = urllib.request.Request(url, method=method, headers={"Authorization": f"Bearer {registry.token}", "Accept": "application/vnd.github+json"})
        with urllib.request.urlopen(ask, timeout=60) as r:
            return json.loads(r.read() or b"null")

    versions, page = [], 1
    while got := github("GET", f"{at}?per_page=100&page={page}"):
        versions += got
        page += 1

    def about(v):
        # one whose tag has moved on is no entry any more
        tags = v["metadata"]["container"]["tags"]
        now = registry.entry(tags[0]) if tags else None
        return (v["id"], int(now["annotations"]["used"]), now["layers"][0]["size"]) if now else (v["id"], 0, 0)

    with concurrent.futures.ThreadPoolExecutor(16) as pool:
        entries = list(pool.map(about, versions))
        out = stale(entries, time.time())
        list(pool.map(lambda i: github("DELETE", f"{at}/{i}"), out))
    print(f"{len(entries)} entries, {sum(e[2] for e in entries) / 1e9:.1f} GB; {len(out)} deleted")


if __name__ == "__main__":
    here = Registry(f"{os.environ['GITHUB_REPOSITORY']}/nix", os.environ.get("GH_TOKEN", ""))
    if sys.argv[1] == "serve":
        server = http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[2])), answers(here))
        server.daemon_threads = True
        server.serve_forever()
    elif sys.argv[1] == "push":
        push(here)
    else:
        clean(here)
