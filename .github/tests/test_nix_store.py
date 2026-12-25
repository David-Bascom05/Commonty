"""The VM tests' store (.github/nix-store.py), against a registry of its own:
what is put is served back as Nix asks for it, a token stays with the
registry, and what goes is what was not used, then what is over the cap."""
import hashlib
import http.server
import importlib.util
import json
import pathlib
import tempfile
import threading
import unittest
import urllib.error
import urllib.request
from unittest import mock

GITHUB = pathlib.Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("nix_store", GITHUB / "nix-store.py")
assert spec and spec.loader
store = importlib.util.module_from_spec(spec)
spec.loader.exec_module(store)


class Ghcr(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    blobs: dict[str, bytes] = {}
    tags: dict[str, bytes] = {}
    leaked: list[str] = []
    public = False

    def log_message(self, *_):
        pass

    def say(self, code, body=b"", **headers):
        self.send_response(code)
        for k, v in {**headers, "Content-Length": str(len(body))}.items():
            self.send_header(k, v)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    def handle_any(self):
        data = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        path, _, query = self.path.partition("?")
        last = path.rsplit("/", 1)[1]
        if path == "/token":
            known = self.headers.get("Authorization") or self.public
            return self.say(200, b'{"token": "bearer"}') if known else self.say(403)
        if path.startswith("/far/"):
            # another host in earnest: the token is not for it
            self.leaked.extend(filter(None, [self.headers.get("Authorization")]))
            return self.say(200, self.blobs[last])
        if self.headers.get("Authorization") != "Bearer bearer":
            return self.say(401)
        if "/uploads/" in path:
            if self.command == "POST":
                return self.say(202, Location=path + "1")
            what = query.removeprefix("digest=")
            if store.digest(data) != what:
                return self.say(400)
            self.blobs[what] = data
            return self.say(201)
        if "/blobs/" in path:
            return self.say(307, Location=f"http://{self.headers['Host']}/far/{last}") if last in self.blobs and self.command == "GET" else self.say(200 if last in self.blobs else 404)
        if self.command == "PUT":
            self.tags[last] = data
            return self.say(201)
        return self.say(200, self.tags[last]) if last in self.tags else self.say(404)

    do_GET = do_HEAD = do_POST = do_PUT = handle_any


def up(handler):
    s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    s.daemon_threads = True
    threading.Thread(target=s.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{s.server_address[1]}"


class Store(unittest.TestCase):
    def setUp(self):
        Ghcr.blobs, Ghcr.tags, Ghcr.leaked = {}, {}, []
        self.registry = store.Registry("Some/Repo/nix", "secret", up(Ghcr))

    def kept(self, path, nar, index):
        """`path` pushed from a machine that built it; the index of it"""
        sha = hashlib.sha256(nar).hexdigest()
        info = {"narHash": "sha256-x", "narSize": 5, "references": ["/nix/store/b-c"], "deriver": "/nix/store/d.drv"}
        self.registry.blob(f"sha256:{sha}", nar, len(nar))
        self.registry.name_(sha, f"sha256:{sha}", len(nar))
        name = path.removeprefix("/nix/store/")[:32]
        pathlib.Path(index, f"{name}.narinfo").write_text(store.narinfo(path, info, sha, len(nar)))
        return name, sha

    def ask(self, index, *paths):
        out = []
        with http.server.ThreadingHTTPServer(("127.0.0.1", 0), store.answers(self.registry, index)) as s:
            threading.Thread(target=s.serve_forever, daemon=True).start()
            for path in paths:
                try:
                    with urllib.request.build_opener(store.Stay).open(f"http://127.0.0.1:{s.server_address[1]}/{path}") as r:
                        out.append((r.status, r.read().decode()))
                except urllib.error.HTTPError as e:
                    out.append((e.code, e.headers.get("Location")))
            s.shutdown()
        return out

    def test_what_is_kept_is_served(self):
        with tempfile.TemporaryDirectory() as index:
            name, sha = self.kept(f"/nix/store/{'a' * 32}-b", b"a nar" * 1000, index)
            info, nar = self.ask(index, f"{name}.narinfo", f"nar/{sha}.nar.zst")
        self.assertEqual(info[0], 200)
        self.assertIn(f"StorePath: /nix/store/{name}-b\nURL: nar/{sha}.nar.zst\n", info[1])
        self.assertEqual((nar[0], nar[1].rsplit("/", 1)[1]), (302, f"sha256:{sha}"))
        with urllib.request.urlopen(nar[1]) as r:
            self.assertEqual(r.read(), b"a nar" * 1000)
        self.assertEqual(Ghcr.leaked, [])

    def test_the_registry_never_tells_which_file_is_a_path(self):
        """another branch may write there what it likes: only the index is believed"""
        with tempfile.TemporaryDirectory() as theirs, tempfile.TemporaryDirectory() as mine:
            name, _ = self.kept(f"/nix/store/{'a' * 32}-b", b"another branch's", theirs)
            Ghcr.tags[name] = next(iter(Ghcr.tags.values()))
            self.assertEqual(self.ask(mine, f"{name}.narinfo", "../x.narinfo"), [(404, None), (404, None)])

    def test_nothing_is_kept_where_a_stranger_can_read(self):
        self.assertTrue(store.private(self.registry))
        with mock.patch.object(Ghcr, "public", True), mock.patch.object(store.subprocess, "run") as ran:
            self.assertFalse(store.private(self.registry))
            with self.assertRaises(SystemExit):
                store.push(self.registry, "/none", "/none")
        ran.assert_not_called()
        self.assertEqual(list(Ghcr.tags), ["empty"])

    def test_another_file_than_named_is_not_taken(self):
        with self.assertRaises(RuntimeError):
            self.registry.blob("sha256:" + "0" * 64, b"x", 1)

    def test_only_what_was_built(self):
        i = {"deriver": "/nix/store/x.drv", "signatures": []}
        self.assertEqual(list(store.ours({
            "/nix/store/built": i,
            "/nix/store/nixpkgs": {**i, "signatures": ["cache.nixos.org-1:abc"]},
            "/nix/store/source": {**i, "deriver": None},
            "/nix/store/x.drv": i,
        })), ["/nix/store/built"])

    def test_unused_goes_then_the_longest_unused(self):
        now, day = 100 * 86400, 86400
        gb = 10**9
        self.assertEqual(store.stale([("new", now, gb), ("old", now - 15 * day, gb), ("week", now - 7 * day, gb)], now), ["old"])
        self.assertEqual(store.stale([("a", now, 20 * gb), ("b", now - day, 9 * gb), ("c", now - 2 * day, 2 * gb)], now), ["c"])


if __name__ == "__main__":
    unittest.main()
