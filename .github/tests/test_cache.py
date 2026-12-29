#!/usr/bin/env python3
# The rules of .github/actions/cargo-cache/cache.py: which caches main's
# caches job deletes, and how file times come back after a restore.
# Run: python3 -B .github/tests/test_cache.py
import contextlib
import io
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(os.path.dirname(HERE), "actions", "cargo-cache"))
import cache  # noqa: E402


# main restores differently: a test of that names the branch itself, and no
# test takes it from the run it is part of
def setUpModule():
    ref = mock.patch.dict(os.environ, {"GITHUB_REF": "refs/heads/queue/7"})
    ref.start()
    unittest.addModuleCleanup(ref.stop)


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

    def test_the_3d_program_keeps_its_newest(self):
        old = c("shapes-Linux-X64-aaaa-1111", "2026-12-20T00:00:00Z", 1)
        new = c("shapes-Linux-X64-bbbb-2222", "2026-12-21T00:00:00Z", 2)
        self.assertEqual({x["id"] for x in cache.stale([new, old])}, {1})
        self.assertIn("shapes", " ".join(cache.over([sized(new["key"], 1.0)])))

    def test_what_no_workflow_writes_goes(self):
        caches = [c("v0-rust-deps-nodebug-steps-test-Linux-x64-178d34f1-081812ed", "2026-12-20T00:00:00Z", 1),
                  c("zzz5h4ckjkgvshpbmj8w0n6rqrxah7sv.narinfo", "2026-12-20T00:00:00Z", 2),
                  c("0mca18hlf96jmvml1zyszybkfkw13vc7jvwdmqykdiypbfncnl3y.nar.zstd-gW9p", "2026-12-20T00:00:00Z", 3),
                  c("determinatesystem-magic-nix-cache-X64-Linux-4cad", "2026-12-20T00:00:00Z", 4),
                  c("lean-build-abc", "2026-12-20T00:00:00Z", 5)]
        self.assertEqual({x["id"] for x in cache.stale(caches)}, {1, 2, 3, 4})


def sized(key, gb, at="2026-12-22T00:00:00Z", i=0):
    return dict(c(key, at, i), size_in_bytes=int(gb * cache.GB))


class Budget(unittest.TestCase):
    def test_what_main_saves_fits_github_s_10_gb_with_room(self):
        self.assertLessEqual(sum(cache.BUDGET.values()), cache.ROOM)
        self.assertLess(cache.ROOM, 10 * cache.GB)

    def test_a_cache_over_its_line_is_said(self):
        fine = sized("cargo-macOS26-ARM64-platforms-1.92.0-aaaa-sha1", 1.0)
        fat = sized("cargo-Linux-X64-android-1.92.0-aaaa-sha1", 2.0)
        got = cache.over([fine, fat])
        self.assertEqual(len(got), 1, got)
        self.assertIn("cargo-Linux-X64-android", got[0])

    def test_all_of_them_over_the_room_is_said(self):
        got = cache.over([sized(f"other-{i}", 3.5) for i in range(3)])
        self.assertIn("GitHub's 10", " ".join(got))

    def test_no_job_restores_the_bundles_caches(self):
        bundle = sized("cargo-Linux-X64-bundle-1.92.0-aaaa-sha1", 1.0, i=1)
        test = sized("cargo-Linux-X64-linux-test-1.92.0-aaaa-sha1", 1.0, i=2)
        self.assertEqual([x["id"] for x in cache.stale([bundle, test])], [1])

    def test_the_newest_of_what_nix_reads_stays(self):
        old, new = sized("nix-crates-aa", 0.3, "2026-12-21T00:00:00Z", 1), sized("nix-crates-bb", 0.3, "2026-12-22T00:00:00Z", 2)
        kept = sized("nix-kept-aa", 0.1, "2026-12-20T00:00:00Z", 3)
        self.assertEqual([x["id"] for x in cache.stale([old, new, kept])], [1])
        was, now = sized("nix-translate-aa", 0.1, "2026-12-20T00:00:00Z", 4), sized("nix-translate-bb", 0.1, "2026-12-21T00:00:00Z", 5)
        self.assertEqual([x["id"] for x in cache.stale([was, now, kept])], [4])
        self.assertEqual(cache.over([new]), [])
        self.assertEqual(len(cache.over([sized("nix-crates-cc", 0.9)])), 1)

    def test_storage_keeps_its_newest_cache(self):
        old = sized("v0-rust-storage-feedback-Linux-x64-aaaa-1", 0.5, "2026-12-21T00:00:00Z", 1)
        new = sized("v0-rust-storage-feedback-Linux-x64-aaaa-2", 0.5, "2026-12-22T00:00:00Z", 2)
        self.assertEqual([x["id"] for x in cache.stale([old, new])], [1])
        self.assertIn(cache.STORAGE.removeprefix("v0-rust-").rstrip("-"),
                      open(os.path.join(os.path.dirname(HERE), "workflows", "storage.yml")).read())


class Said(unittest.TestCase):
    def test_hit_or_miss_and_which(self):
        self.assertEqual(cache.said("", "p-1", "p-"), "miss")
        self.assertIn("very commit", cache.said("p-1", "p-1", "p-"))
        self.assertIn("this lock", cache.said("p-0", "p-1", "p-"))
        self.assertIn("older", cache.said("q-0", "p-1", "p-"))

    def run_cache(self, d, *args):
        script = os.path.join(os.path.dirname(HERE), "actions", "cargo-cache", "cache.py")
        return subprocess.run([sys.executable, "-B", script, *args], cwd=d, capture_output=True,
                              text=True, check=True)

    def test_a_miss_warns_and_what_is_compiled_after_it_is_counted(self):
        with tempfile.TemporaryDirectory() as d:
            subprocess.run(["git", "init", "-q"], cwd=d, check=True)
            debug = os.path.join(d, "target", "debug")

            def built(name, at=None, old=False):
                crate, unit = name.split("-")
                at_dir = os.path.join(debug, ".fingerprint", name) if old else os.path.join(debug, "build", crate, unit, "fingerprint")
                os.makedirs(at_dir, exist_ok=True)
                stamp = os.path.join(at_dir, "invoked.timestamp")
                with open(stamp, "w"):
                    pass
                if at:
                    os.utime(stamp, (at, at))

            built("old-0123", 1_000_000_000)
            out = self.run_cache(d, "restore", "target", "")
            self.assertIn("::warning", out.stdout)
            self.assertIn("cache: miss", out.stderr)
            later = os.stat(os.path.join(d, "target", cache.RESTORED)).st_mtime + 5
            for name in ("syn-aaaa", "syn-bbbb", "serde-cccc"):
                built(name, later)
            built("libc-dddd", later, old=True)
            self.assertIn("compiled 3 crates (4 builds of them)", self.run_cache(d, "report", "target").stderr)


class Lock(unittest.TestCase):
    """What makes main build every crate again: an outside one, not a line of ours"""
    LOCK = """version = 4

[[package]]
name = "ours"
version = "0.1.0"
dependencies = [
 "serde",
]

[[package]]
name = "serde"
version = "1.0.1"
source = "registry+x"
checksum = "aa"
"""
    TOML = """[workspace]
members = ["ours"]

[profile.dev]
debug = 1

[profile.dev.package."*"]
opt-level = 1
"""

    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(d.name)
        self.write()

    def write(self, lock=("", ""), toml=("", "")):
        pathlib.Path("Cargo.lock").write_text(self.LOCK.replace(*lock))
        pathlib.Path("Cargo.toml").write_text(self.TOML.replace(*toml))

    def key(self, cargo="cargo 1", **changed):
        self.write(**changed)
        with mock.patch.object(cache.subprocess, "run", return_value=mock.Mock(stdout=cargo)):
            return cache.lock()

    def test_a_line_about_our_own_crates_keeps_the_key(self):
        one = self.key()
        self.assertEqual(one, self.key(lock=(' "serde",', ' "other",\n "serde",')))
        self.assertEqual(one, self.key(lock=("0.1.0", "0.2.0")))
        self.assertEqual(one, self.key(toml=('["ours"]', '["ours", "new"]')))

    def test_an_outside_crate_a_profile_or_cargo_changes_it(self):
        keys = [self.key(), self.key(lock=("1.0.1", "1.0.2")), self.key(lock=('"aa"', '"ab"')), self.key(cargo="cargo 2"),
                self.key(toml=("debug = 1", "debug = 2")), self.key(toml=("opt-level = 1", "opt-level = 3")),
                self.key(toml=("[profile.dev]", "[patch.crates-io]\nserde = 1\n\n[profile.dev]"))]
        self.assertEqual(len(set(keys)), len(keys))

    def left(self, ref="refs/heads/main", **changed):
        """What a restore leaves of a build by the files as they were"""
        self.write()
        for crate in ("ours", "serde"):
            for at in ("target/debug", "target/x/debug"):
                pathlib.Path(at, "build", crate, "01").mkdir(parents=True, exist_ok=True)
                pathlib.Path(at, "build", crate, "01", "out").write_text("x")
        with contextlib.redirect_stderr(io.StringIO()), contextlib.redirect_stdout(io.StringIO()):
            with mock.patch.dict(os.environ, {"GITHUB_REF": "refs/heads/main"}):
                cache.own_afresh("target")
                for f in ("target/debug", "target/x/debug"):
                    pathlib.Path(f, "build", "ours", "01").mkdir(parents=True, exist_ok=True)
            self.write(**changed)
            with mock.patch.dict(os.environ, {"GITHUB_REF": ref}):
                cache.restore("target", "p-src", "p-src2", "p-")
        return sorted(str(p.relative_to("target")) for p in pathlib.Path("target").glob("**/build/*"))

    def test_main_builds_our_own_afresh_once_their_files_changed(self):
        serde = ["debug/build/serde", "x/debug/build/serde"]
        both = sorted(["debug/build/ours", "x/debug/build/ours", *serde])
        line = {"lock": (' "serde",', ' "other",\n "serde",')}
        self.assertEqual(self.left(), both)
        self.assertEqual(self.left(**line), serde)
        # a queue run saves nothing: it builds on what is there
        self.assertEqual(self.left(ref="refs/heads/queue/7", **line), both)


class Grow(unittest.TestCase):
    def restored(self, ref, matched):
        with tempfile.TemporaryDirectory() as d:
            here = os.getcwd()
            os.chdir(d)
            try:
                os.makedirs("target/debug")
                pathlib.Path("target/debug/old-crate").write_text("x")
                for name in ("Cargo.lock", "Cargo.toml"):
                    pathlib.Path(name).write_text("")
                with mock.patch.dict(os.environ, {"GITHUB_REF": ref}), contextlib.redirect_stderr(io.StringIO()), \
                        contextlib.redirect_stdout(io.StringIO()):
                    cache.restore("target", matched, "cargo-a-lock1-src2", "cargo-a-lock1-")
                return os.path.exists("target/debug/old-crate")
            finally:
                os.chdir(here)

    def test_main_never_saves_one_lock_file_s_build_on_top_of_another_s(self):
        self.assertFalse(self.restored("refs/heads/main", "cargo-a-lock0-src1"))
        self.assertTrue(self.restored("refs/heads/main", "cargo-a-lock1-src1"))
        # a queue run saves nothing: it builds on whatever is nearest
        self.assertTrue(self.restored("refs/heads/queue/7", "cargo-a-lock0-src1"))


class Prune(unittest.TestCase):
    def test_what_no_run_reads_goes_and_the_programs_stay(self):
        with tempfile.TemporaryDirectory() as d:
            target = os.path.join(d, "target")
            files = ["debug/deps/walls-0123", "debug/incremental/x/a.o", "quick/bundle/deb/a.deb",
                     "debug/build/bundle-0123/output"]
            # a unit's folder: a test's executable goes, a program's and what clippy says of a test stay
            units = {"walls/aaaa": ("test-lib-walls", 200_000), "app/bbbb": ("bin-app", 200_000), "walls/cccc": ("test-lib-walls", 0)}
            for unit, (said, size) in units.items():
                for part in ("fingerprint", "out"):
                    os.makedirs(os.path.join(target, "debug/build", unit, part))
                pathlib.Path(target, "debug/build", unit, "fingerprint", said).write_text("x")
                pathlib.Path(target, "debug/build", unit, "out", "made").write_bytes(b"x" * size)
            for name in files:
                p = os.path.join(target, name)
                os.makedirs(os.path.dirname(p), exist_ok=True)
                with open(p, "w") as f:
                    f.write("x")
            cache.prune(target)
            self.assertEqual([os.path.exists(os.path.join(target, n)) for n in files], [True, False, False, True])
            self.assertEqual([os.path.exists(os.path.join(target, "debug/build", u, "out/made")) for u in units], [False, True, True])


class Times(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(d.name)
        subprocess.run(["git", "init", "-q"], check=True)

    def write(self, files):
        for name, text in files.items():
            os.makedirs(os.path.dirname(name) or ".", exist_ok=True)
            pathlib.Path(name).write_text(text)

    # a run on a fresh checkout: every file new, then the cache restored
    def run_begins(self, matched="cargo-key"):
        subprocess.run(["git", "add", "-A", "--", ".", ":!target"], check=True)
        for root, _, names in os.walk("."):
            if not root.startswith(("./target", "./.git")):
                for name in names:
                    os.utime(os.path.join(root, name))
        with contextlib.redirect_stderr(io.StringIO()), contextlib.redirect_stdout(io.StringIO()):
            cache.restore("target", matched)
        return time.time_ns()

    def main_saves(self):
        with contextlib.redirect_stderr(io.StringIO()):
            cache.prune("target")

    def test_a_file_keeps_the_time_its_content_came_however_often_the_cache_is_saved(self):
        self.write({"a/a.rs": "x", "b/b.rs": "x"})
        first = self.run_begins("")
        self.write({"b/b.rs": "y", "b/new.rs": "y"})
        second = self.run_begins()
        self.run_begins()
        at = lambda f: os.stat(f).st_mtime_ns
        self.assertLess(max(at("a/a.rs"), at("a")), first)
        for f in ("b/b.rs", "b/new.rs", "b"):
            self.assertTrue(first < at(f) < second, f)

    def test_nothing_beside_the_cache_makes_every_file_new(self):
        self.write({"a.rs": "x", "target/.commonty-commit": "0" * 40})
        before = time.time_ns()
        self.run_begins()
        self.assertGreaterEqual(os.stat("a.rs").st_mtime_ns, before)

    # The tests' own copy of a crate (here with a feature only they turn on),
    # left behind by a run of main that built the programs alone, and saved again
    def test_a_copy_main_left_behind_is_built_again(self):
        crate = '[package]\nname = "{}"\nversion = "0.1.0"\nedition = "2021"\n'
        self.write({
            "Cargo.toml": '[workspace]\nmembers = ["low", "high"]\nresolver = "2"\n',
            "low/Cargo.toml": crate.format("low") + "[features]\ntesting = []\n",
            "low/src/lib.rs": "pub fn one() {}\n",
            "high/Cargo.toml": crate.format("high") + '[dependencies]\nlow = { path = "../low" }\n'
                               '[dev-dependencies]\nlow = { path = "../low", features = ["testing"] }\n',
            "high/src/lib.rs": "pub fn go() { low::one() }\n",
        })
        env = {k: v for k, v in os.environ.items() if not k.startswith("CARGO_")} | {"CARGO_TARGET_DIR": "target"}
        cargo = lambda *a: subprocess.run(["cargo", *a, "--offline"], env=env, capture_output=True, text=True)
        tests = ("test", "--no-run", "-p", "high")
        self.run_begins("")
        self.assertEqual(cargo(*tests).returncode, 0)
        self.main_saves()
        self.write({"low/src/lib.rs": "pub fn one() {}\npub fn two() {}\n", "high/src/lib.rs": "pub fn go() { low::two() }\n"})
        self.run_begins()
        self.assertEqual(cargo("build", "--profile", "test", "--lib", "--bins").returncode, 0)
        self.main_saves()
        self.run_begins()
        got = cargo(*tests)
        self.assertEqual(got.returncode, 0, got.stderr)


class Window(unittest.TestCase):
    """A change is never tested in a window of other Rust than its own: with
    cargo itself, a window made of a crate and a page, on main's build"""
    FILES = {
        "Cargo.toml": '[workspace]\nmembers = ["core", "window"]\nresolver = "2"\n',
        "Cargo.lock": 'version = 4\n\n[[package]]\nname = "core-of-it"\nversion = "0.1.0"\n\n'
                      '[[package]]\nname = "window"\nversion = "0.1.0"\ndependencies = [\n "core-of-it",\n]\n',
        "core/Cargo.toml": '[package]\nname = "core-of-it"\nversion = "0.1.0"\nedition = "2021"\n',
        "core/src/lib.rs": 'pub const RUST: &str = "rust 1";\n',
        "window/Cargo.toml": '[package]\nname = "window"\nversion = "0.1.0"\nedition = "2021"\n[dependencies]\ncore-of-it = { path = "../core" }\n',
        "window/build.rs": 'fn main() { println!("cargo:rerun-if-changed=../web"); }\n',
        "window/src/main.rs": 'fn main() { print!("{}, {}", core_of_it::RUST, include_str!("../../web/page.js")); }\n',
        "web/page.js": "page 1",
        ".gitignore": "target\n",
    }

    def git(self, *args):
        return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.org", *args], cwd=self.d, check=True, capture_output=True, text=True).stdout.strip()

    def commit(self, **files):
        for name, text in files.items():
            path = pathlib.Path(self.d, name)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        self.git("add", "-A")
        self.git("commit", "-qm", "x")
        return self.git("rev-parse", "HEAD")

    def run_at(self, commit, ref, matched="cargo-key"):
        """A run's checkout, its restore and its build: what the window says, and the crates compiled"""
        self.git("checkout", "-q", commit)
        for f in self.git("ls-files").splitlines():
            os.utime(os.path.join(self.d, f))  # a checkout's files are all new
        script = os.path.join(os.path.dirname(HERE), "actions", "cargo-cache", "cache.py")
        subprocess.run([sys.executable, "-B", script, "restore", "target", matched], cwd=self.d, check=True, capture_output=True, env=self.env | {"GITHUB_REF": ref})
        r = subprocess.run(["cargo", "build", "--offline"], cwd=self.d, check=True, capture_output=True, text=True, env=self.env)
        said = subprocess.run([os.path.join(self.d, "target/debug/window")], check=True, capture_output=True, text=True).stdout
        return said, sorted(line.split()[1] for line in r.stderr.splitlines() if line.strip().startswith("Compiling"))

    def test_the_window_is_the_head_s_own_rust_and_pages(self):
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("CARGO_", "RUSTC"))}
        with tempfile.TemporaryDirectory() as d:
            self.d = d
            self.git("init", "-q")
            older = self.commit(**self.FILES)
            base = self.commit(**{"core/src/lib.rs": 'pub const RUST: &str = "rust 2";\n'})
            page = self.commit(**{"web/page.js": "page 2"})
            both = self.commit(**{"web/page.js": "page 3", "core/src/lib.rs": 'pub const RUST: &str = "rust 3";\n'})
            self.assertEqual(self.run_at(base, "refs/heads/main", "")[0], "rust 2, page 1")
            kept = os.path.join(d, "..", os.path.basename(d) + "-kept")
            self.addCleanup(shutil.rmtree, kept, True)
            shutil.copytree(os.path.join(d, "target"), kept, symlinks=True)
            for head, said, built in ((page, "rust 2, page 2", ["window"]), (both, "rust 3, page 3", ["core-of-it", "window"]), (older, "rust 1, page 1", ["core-of-it", "window"])):
                shutil.rmtree(os.path.join(d, "target"))
                # as it is unpacked: with the times it had
                shutil.copytree(kept, os.path.join(d, "target"), symlinks=True)
                self.assertEqual(self.run_at(head, "refs/heads/queue/7"), (said, built))

    def test_the_key_names_the_rust_and_no_page(self):
        action = pathlib.Path(os.path.dirname(HERE), "actions/cargo-cache/action.yml").read_text()
        named = re.search(r"git ls-files -s -- (.+?) \|", action)[1]
        for part in ("'*.rs'", "'*Cargo.toml'", "Cargo.lock", "rust-toolchain.toml"):
            self.assertIn(part, named)
        self.assertNotIn("app/web", named)


if __name__ == "__main__":
    unittest.main()
