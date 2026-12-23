"""tests/prebuilt.sh take, against files: what the VM tests may take in place
of building (docs/design/repository-ci.md, VM tests' builds, Threats)."""
import hashlib
import io
import json
import pathlib
import os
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
            self.parts.append({"url": path.as_uri(), "sha256": hashlib.sha256(chunk).hexdigest()})

    def take(self, parts):
        pin = self.tmp / "prebuilt.json"
        if parts is not None:
            pin.write_text(json.dumps({"parts": parts}))
        return subprocess.run(["bash", str(ROOT / "tests/prebuilt.sh"), "take", str(pin), str(self.tmp / "out")],
                              capture_output=True, text=True, timeout=30)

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

    def test_how_much_of_today_s_crates_a_pin_holds(self):
        # a stand-in nix: one test, four crates
        stubs = self.tmp / "bin"
        stubs.mkdir()
        hashes = [c * 32 for c in "abcd"]
        drvs = " ".join(f"/nix/store/{h}-rust_x-1.drv" for h in hashes)
        # asked for the tests' names, then for their drivers' derivations
        (stubs / "nix").write_text('#!/bin/sh\ncase "$*" in *attrNames*) echo \'["t"]\';; *) echo \'["/nix/store/t.drv"]\';; esac\n')
        (stubs / "nix-store").write_text(f"#!/bin/sh\nprintf '%s\\n' {drvs} /nix/store/{'e' * 32}-source.drv\n")
        for stub in stubs.iterdir():
            stub.chmod(0o755)
        pin = self.tmp / "pin.json"
        env = dict(os.environ, PATH=f"{stubs}:{os.environ['PATH']}")

        def stale():
            return subprocess.run(["bash", str(ROOT / "tests/prebuilt.sh"), "stale", str(pin)], env=env,
                                  capture_output=True, text=True, check=True, timeout=30).stdout.strip()

        self.assertEqual(stale(), "100", "nothing published")
        pin.write_text(json.dumps({"drvs": hashes[:3]}))
        self.assertEqual(stale(), "25")


if __name__ == "__main__":
    unittest.main()
