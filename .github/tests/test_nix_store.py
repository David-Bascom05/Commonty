"""The VM tests' store (.github/nix-store.py), against a registry of its own:
what is put is served back as Nix asks for it, a token stays with the
registry, and what goes is what was not used, then what is over the cap."""
import hashlib
import http.server
import importlib.util
import json
import pathlib
import threading
import unittest
import urllib.error
import urllib.request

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
            return self.say(200, b'{"token": "bearer"}')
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

    def test_what_is_put_is_served(self):
        nar = b"a nar" * 1000
        sha = hashlib.sha256(nar).hexdigest()
        self.registry.blob(f"sha256:{sha}", nar, len(nar))
        info = {"narHash": "sha256-x", "narSize": 5, "references": ["/nix/store/b-c"], "deriver": "/nix/store/d.drv"}
        self.registry.name_("a" * 32, store.narinfo("/nix/store/a-b", info, sha, len(nar)), f"sha256:{sha}", len(nar))
        with http.server.ThreadingHTTPServer(("127.0.0.1", 0), store.answers(self.registry)) as s:
            threading.Thread(target=s.serve_forever, daemon=True).start()
            at = f"http://127.0.0.1:{s.server_address[1]}"
            told = urllib.request.urlopen(f"{at}/{'a' * 32}.narinfo").read().decode()
            self.assertIn("StorePath: /nix/store/a-b\n", told)
            url = told.split("URL: ")[1].split("\n")[0]
            with self.assertRaises(urllib.error.HTTPError) as none:
                urllib.request.urlopen(f"{at}/{'z' * 32}.narinfo")
            self.assertEqual(none.exception.code, 404)
            far = urllib.request.build_opener(store.Stay).open
            with self.assertRaises(urllib.error.HTTPError) as moved:
                far(f"{at}/{url}")
            self.assertEqual(moved.exception.code, 302)
            s.shutdown()
        self.assertEqual(Ghcr.leaked, [])
        self.assertEqual(json.loads(Ghcr.tags["a" * 32])["layers"][0]["digest"], f"sha256:{sha}")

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
