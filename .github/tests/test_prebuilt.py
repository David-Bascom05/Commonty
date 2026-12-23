"""tests/prebuilt.sh take, against files: what the VM tests may take in place
of building (docs/design/repository-ci.md, VM tests' builds, Threats)."""
import hashlib
import io
import json
import os
import pathlib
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


class Timed(unittest.TestCase):
    """`timed`, against a stand-in nix: which derivation it makes, and what it
    says of it"""

    DRV = "/nix/store/" + "a" * 32 + "-0-ubuntu-slim-root.drv"

    def timed(self, plan, *args):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        bin = pathlib.Path(tmp.name)
        other = "/nix/store/" + "b" * 32 + "-ubuntu-slim-root-helper.drv"
        (bin / "nix-store").write_text(f"#!/bin/sh\nprintf '%s\\n' {other} {self.DRV}\n")
        (bin / "nix").write_text(f"""#!/bin/sh
echo "$@" >> {bin}/calls
case "$*" in *--dry-run*) echo '{plan}' >&2 ;; esac
""")
        for f in ("nix", "nix-store"):
            (bin / f).chmod(0o755)
        got = subprocess.run(["bash", str(ROOT / "tests/prebuilt.sh"), "timed", "ref.driver", *args],
                             env={**os.environ, "PATH": f"{bin}:{os.environ['PATH']}"},
                             capture_output=True, text=True, timeout=30)
        self.assertEqual(got.returncode, 0, got.stderr)
        return got.stdout, (bin / "calls").read_text().splitlines()

    def test_a_root_to_be_built_is_said_built(self):
        out, calls = self.timed(f"this derivation will be built: {self.DRV}")
        self.assertRegex(out, r"Ubuntu slim root built in \d+ s")
        self.assertIn(f"build -L --no-link {self.DRV}^*", calls)

    def test_a_stored_root_is_said_fetched_from_the_substituter(self):
        out, calls = self.timed("this path will be fetched", "file:///x?trusted=true")
        self.assertRegex(out, r"Ubuntu slim root fetched in \d+ s")
        self.assertIn(f"build -L --no-link {self.DRV}^* --fallback --option extra-substituters "
                      "file:///x?trusted=true", calls)


class Make(unittest.TestCase):
    """`make`, against a stand-in nix: the crates and the roots, each in its
    own parts under its own pin"""

    def test_the_slim_roots_are_pinned_apart_from_the_crates(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        top = pathlib.Path(tmp.name)
        (top / "tests").mkdir()
        (top / "tests/default.nix").write_text("")
        h = "/nix/store/" + "a" * 32
        closure = [f"{h}-rust_x-1.0.drv", f"{h}-0-ubuntu-slim-root.drv", f"{h}-other.drv"]
        (top / "nix-store").write_text("#!/bin/sh\nprintf '%s\\n' " + " ".join(closure) + "\n")
        # build says what it was given; copy writes a cache of it
        (top / "nix").write_text(f"""#!/bin/sh
case $1 in
  build) shift 3; printf '%s\\n' "$@" ;;
  copy) mkdir -p {top}/out/cache/nar; cat > {top}/out/cache/paths ;;
  *) echo {h}-driver.drv ;;
esac
""")
        for f in ("nix", "nix-store"):
            (top / f).chmod(0o755)
        got = subprocess.run(["bash", str(ROOT / "tests/prebuilt.sh"), "make", "out", "some-check"], cwd=top,
                             env={**os.environ, "PATH": f"{top}:{os.environ['PATH']}"},
                             capture_output=True, text=True, timeout=30)
        self.assertEqual(got.returncode, 0, got.stderr)
        for pin, name, drv in (("prebuilt.json", "crates", closure[0]),
                               ("prebuilt-root.json", "ubuntu-root", closure[1])):
            parts = json.loads((top / "out" / pin).read_text())["parts"]
            whole = b"".join((top / "out" / p["url"].rsplit("/", 1)[1]).read_bytes() for p in parts)
            with tarfile.open(fileobj=io.BytesIO(whole)) as tar:
                self.assertEqual(tar.extractfile("./paths").read().decode(), f"{drv}^*\n")
            self.assertTrue(all(f"/ci-inputs-vm-{name}-" in p["url"] for p in parts))
            self.assertIn(f"tests/{pin}", got.stdout)


if __name__ == "__main__":
    unittest.main()
