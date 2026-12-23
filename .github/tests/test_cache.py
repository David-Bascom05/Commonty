#!/usr/bin/env python3
# The rules of .github/actions/cargo-cache/cache.py: which caches main's
# caches job deletes, and how file times come back after a restore.
# Run: python3 -B .github/tests/test_cache.py
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(os.path.dirname(HERE), "actions", "cargo-cache"))
import cache  # noqa: E402


def c(key, at, i=0):
    return {"id": i, "key": key, "created_at": at}


class Stale(unittest.TestCase):
    def test_the_newest_of_each_job_and_system_stays(self):
        new = c("cargo-Linux-X64-linux-test-1.92.0-aaaa-sha2", "2026-12-20T02:00:00Z", 1)
        old = c("cargo-Linux-X64-linux-test-1.92.0-aaaa-sha1", "2026-12-20T01:00:00Z", 2)
        other = c("cargo-Linux-X64-linux-walk-1.92.0-aaaa-sha1", "2026-12-20T01:00:00Z", 3)
        lock = c("cargo-Linux-X64-linux-test-1.92.0-bbbb-sha0", "2026-12-19T01:00:00Z", 4)
        mac = c("cargo-macOS26-ARM64-platforms-1.92.0-aaaa-sha1", "2026-12-20T01:00:00Z", 5)
        doomed = {x["id"] for x in cache.stale([new, old, other, lock, mac])}
        self.assertEqual(doomed, {2, 4})

    def test_each_mac_image_keeps_its_own_and_unnamed_ones_go(self):
        # a build against one Xcode's SDK never restores into another image
        m26 = c("cargo-macOS26-ARM64-platforms-1.92.0-aaaa-sha2", "2026-12-22T02:00:00Z", 1)
        m15 = c("cargo-macOS15-ARM64-platforms-1.92.0-aaaa-sha1", "2026-12-22T01:00:00Z", 2)
        intel = c("cargo-macOS15-X64-platforms-1.92.0-aaaa-sha1", "2026-12-22T01:00:00Z", 3)
        unnamed = c("cargo-macOS-ARM64-platforms-1.92.0-aaaa-sha9", "2026-12-22T03:00:00Z", 4)
        self.assertNotEqual(cache.family(m26["key"]), cache.family(m15["key"]))
        self.assertEqual({x["id"] for x in cache.stale([m26, m15, intel, unnamed])}, {4})

    def test_what_no_workflow_writes_goes(self):
        caches = [c("v0-rust-deps-nodebug-steps-test-Linux-x64-178d34f1-081812ed", "2026-12-20T00:00:00Z", 1),
                  c("zzz5h4ckjkgvshpbmj8w0n6rqrxah7sv.narinfo", "2026-12-20T00:00:00Z", 2),
                  c("0mca18hlf96jmvml1zyszybkfkw13vc7jvwdmqykdiypbfncnl3y.nar.zstd-gW9p", "2026-12-20T00:00:00Z", 3),
                  c("determinatesystem-magic-nix-cache-X64-Linux-4cad", "2026-12-20T00:00:00Z", 4),
                  c("lean-build-abc", "2026-12-20T00:00:00Z", 5)]
        self.assertEqual({x["id"] for x in cache.stale(caches)}, {1, 2, 3, 4})


class Times(unittest.TestCase):
    def test_unchanged_files_are_older_than_the_build_changed_ones_new(self):
        with tempfile.TemporaryDirectory() as d:
            run = lambda *a: subprocess.run(["git", *a], cwd=d, check=True, capture_output=True)
            run("init", "-q")
            run("config", "user.email", "t@example.org")
            run("config", "user.name", "t")
            for name in ("a.rs", "b.rs"):
                with open(os.path.join(d, name), "w") as f:
                    f.write("x")
            run("add", ".")
            run("commit", "-q", "-m", "one")
            base = subprocess.run(["git", "rev-parse", "HEAD"], cwd=d, capture_output=True, text=True).stdout.strip()
            with open(os.path.join(d, "b.rs"), "w") as f:
                f.write("y")
            run("commit", "-q", "-am", "two")
            os.makedirs(os.path.join(d, "target"))
            with open(os.path.join(d, "target", cache.COMMIT), "w") as f:
                f.write(base + "\n")
            old = os.getcwd()
            os.chdir(d)
            try:
                cache.restore("target", "cargo-key")
            finally:
                os.chdir(old)
            self.assertEqual(os.stat(os.path.join(d, "a.rs")).st_mtime, cache.OLD)
            self.assertGreater(os.stat(os.path.join(d, "b.rs")).st_mtime, cache.OLD)


class Hostile(unittest.TestCase):
    def test_what_is_beside_the_cache_must_be_a_commit_name(self):
        with tempfile.TemporaryDirectory() as d:
            subprocess.run(["git", "init", "-q"], cwd=d, check=True)
            with open(os.path.join(d, "a.rs"), "w") as f:
                f.write("x")
            subprocess.run(["git", "add", "."], cwd=d, check=True)
            os.makedirs(os.path.join(d, "target"))
            for bad in ("--upload-pack=touch /tmp/x", "HEAD", "0" * 39, "../x"):
                with open(os.path.join(d, "target", cache.COMMIT), "w") as f:
                    f.write(bad + "\n")
                old = os.getcwd()
                os.chdir(d)
                try:
                    cache.restore("target", "cargo-key")
                finally:
                    os.chdir(old)
                # nothing reused: the file keeps the checkout's time
                self.assertGreater(os.stat(os.path.join(d, "a.rs")).st_mtime, cache.OLD, bad)


if __name__ == "__main__":
    unittest.main()
