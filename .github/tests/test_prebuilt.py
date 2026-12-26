"""tests/prebuilt.sh take, against files: what the VM tests may take in place
of building (docs/design/repository-ci.md, VM tests' builds, Threats)."""
import hashlib
import io
import json
import os
import pathlib
import shutil
import subprocess
import tarfile
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]


class Take(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = pathlib.Path(tmp.name)
        buf = io.BytesIO()
        with tarfile.open(fileobj=buf, mode="w") as tar:
            info = tarfile.TarInfo("nix-cache-info")
            data = b"StoreDir: /nix/store\n"
            info.size = len(data)
            tar.addfile(info, io.BytesIO(data))
        whole = buf.getvalue()
        # two parts, as split makes them
        self.parts = []
        for n, chunk in enumerate((whole[:700], whole[700:])):
            path = self.tmp / f"part-{n}"
            path.write_bytes(chunk)
            self.parts.append({"url": path.as_uri(), "sha256": hashlib.sha256(chunk).hexdigest(), "size": len(chunk)})

    def cache(self, files):
        """A folder laid out as our cache serves, {sha256: bytes}, each in
        pieces of 300 bytes"""
        held = self.tmp / "cache-address" / "ci-cache" / "sha256"
        held.mkdir(parents=True)
        for name, data in files.items():
            for n in range(0, len(data), 300):
                (held / f"{name}.{n // 300:03}").write_bytes(data[n:n + 300])
        return (self.tmp / "cache-address").as_uri()

    def take(self, parts, cache=None):
        pin = self.tmp / "prebuilt.json"
        if parts is not None:
            pin.write_text(json.dumps({"parts": parts}))
        return subprocess.run(["bash", str(ROOT / "tests/prebuilt.sh"), "take", str(pin), str(self.tmp / "out")],
                              capture_output=True, text=True, timeout=30,
                              env={**os.environ, "COMMONTY_CACHE": cache or "", "PREBUILT_PIECE": "300"})

    def test_our_cache_is_asked_first_and_the_release_when_it_fails(self):
        whole = [(self.tmp / f"part-{n}").read_bytes() for n in range(2)]
        # both parts from our cache: the release's copies are not needed
        parts = [{**p, "url": (self.tmp / "gone").as_uri()} for p in self.parts]
        got = self.take(parts, self.cache({p["sha256"]: d for p, d in zip(parts, whole)}))
        self.assertEqual((got.returncode, got.stdout), (0, f"file://{self.tmp}/out/cache?trusted=true\n"), got.stderr)
        shutil.rmtree(self.tmp / "out")
        shutil.rmtree(self.tmp / "cache-address")
        # a wrong file and then nothing at all: the release's, and asked once
        got = self.take(self.parts, self.cache({self.parts[0]["sha256"]: b"someone else's"}))
        self.assertEqual(got.returncode, 0, got.stderr)
        self.assertEqual((self.tmp / "out/cache/nix-cache-info").read_text(), "StoreDir: /nix/store\n")
        self.assertEqual(got.stderr.count("our cache did not give"), 1, got.stderr)

    def test_what_main_fills_is_what_a_job_takes(self):
        # commonty-s3 stands in as a copy into the folder the cache serves
        held = self.tmp / "cache-address"
        tool = self.tmp / "bin" / "commonty-s3"
        tool.parent.mkdir()
        tool.write_text(f'#!/bin/sh\n[ "$1" = put ] || exit 0\nmkdir -p "$(dirname "{held}/$2")" && cp "$3" "{held}/$2"\n')
        tool.chmod(0o755)
        pin = self.tmp / "prebuilt.json"
        pin.write_text(json.dumps({"parts": self.parts}))
        put = subprocess.run(["bash", str(ROOT / "tests/prebuilt.sh"), "cache", str(pin), str(self.tmp / "work")],
                             capture_output=True, text=True, timeout=30,
                             env={**os.environ, "PATH": f"{tool.parent}:{os.environ['PATH']}", "PREBUILT_PIECE": "300"})
        self.assertEqual(put.returncode, 0, put.stderr)
        pieces = list((held / "ci-cache" / "sha256").iterdir())
        self.assertEqual(len(pieces), sum((p["size"] + 299) // 300 for p in self.parts))
        self.assertLessEqual(max(f.stat().st_size for f in pieces), 300)
        got = self.take([{**p, "url": (self.tmp / "gone").as_uri()} for p in self.parts], held.as_uri())
        self.assertEqual(got.returncode, 0, got.stderr)
        self.assertNotIn("our cache did not give", got.stderr)
        self.assertEqual((self.tmp / "out/cache/nix-cache-info").read_text(), "StoreDir: /nix/store\n")

    def test_the_pinned_parts_become_a_substituter(self):
        got = self.take(self.parts)
        self.assertEqual(got.returncode, 0, got.stderr)
        self.assertEqual(got.stdout, f"file://{self.tmp}/out/cache?trusted=true\n")
        self.assertEqual((self.tmp / "out/cache/nix-cache-info").read_text(), "StoreDir: /nix/store\n")

    def test_a_changed_asset_stops_the_job(self):
        (self.tmp / "part-1").write_bytes(b"someone else's")
        got = self.take(self.parts)
        self.assertNotEqual(got.returncode, 0)
        self.assertEqual(got.stdout, "")
        self.assertFalse((self.tmp / "out").exists())

    def test_without_a_pin_or_a_download_everything_is_built(self):
        for parts in (None, [{"url": (self.tmp / "gone").as_uri(), "sha256": "0" * 64}]):
            got = self.take(parts)
            self.assertEqual((got.returncode, got.stdout), (0, ""), got.stderr)

    def test_a_file_two_entries_share_outlives_one_of_them(self):
        cache = self.tmp / "cache"
        (cache / "nar").mkdir(parents=True)
        for name, nar, sig in (("ours", "shared", "local"), ("theirs", "shared", "cache.nixos.org-1:x"),
                               ("theirs-alone", "alone", "cache.nixos.org-1:y")):
            (cache / f"{name}.narinfo").write_text(f"URL: nar/{nar}\nSig: {sig}\n")
            (cache / "nar" / nar).write_text("x")
        subprocess.run(["bash", str(ROOT / "tests/prebuilt.sh"), "prune", str(cache), "^Sig: cache.nixos.org-1:"],
                       check=True, timeout=30)
        self.assertEqual(sorted(p.relative_to(cache).as_posix() for p in cache.rglob("*") if p.is_file()),
                         ["nar/shared", "ours.narinfo"])


if __name__ == "__main__":
    unittest.main()
