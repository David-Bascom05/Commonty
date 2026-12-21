#!/usr/bin/env python3
# The rules of .github/changes.py: which jobs a pull request's change needs,
# and that main always runs everything. Run: python3 -B .github/tests/test_changes.py
import os
import subprocess
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import changes  # noqa: E402

PURE = "core/photos/core"  # stands for a crate with no code for one system
SYSTEM_CRATE = "core/storage/store"


def decide(files, head=None, base=None, lines=None, system_crates=(SYSTEM_CRATE,)):
    head, base, lines = head or {}, base or {}, lines or {}

    def tree(d):
        return ["#[cfg(windows)]\nfn x() {}\n"] if d in system_crates else ["fn x() {}\n"]

    reasons = []

    def reasons_of(fs):
        reasons.extend(changes.platform_reasons(
            fs, lambda f: head.get(f, "fn f() { 1 + 1 }\n"), lambda f: base.get(f),
            lambda f: lines.get(f, ["    let a = 1;"]), tree))
        return reasons

    out = changes.plan(files, reasons_of)
    return out, reasons


class Plan(unittest.TestCase):
    def test_web_only_runs_linux_alone(self):
        out, _ = decide(["app/web/photos.js", "app/web/app.css", "app/web/index.html"])
        self.assertTrue(out["app"])
        self.assertFalse(out["platforms"])
        self.assertFalse(out["packaging"])

    def test_walk_script_and_frames_run_linux_alone(self):
        out, _ = decide(["app/tauri/src/walk_layout.js", "app/isolation/index.js", "app/site/git.js",
                         "app/check-native-ui.sh"])
        self.assertTrue(out["app"])
        self.assertFalse(out["platforms"])

    def test_docs_skip_the_app(self):
        out, _ = decide(["docs/design/ci.md", "core/storage/NOTES.md", "app/NOTES.md", "README.md"])
        for job in ("app", "platforms", "android", "packaging"):
            self.assertFalse(out[job], job)

    def test_workers_and_boxes_skip_the_app(self):
        out, _ = decide(["workers/site/index.js", "os/base/default.nix"])
        self.assertFalse(out["app"])
        self.assertFalse(out["platforms"])
        self.assertTrue(out["boxes"])

    def test_the_mail_worker_runs_the_e2e_on_linux(self):
        out, _ = decide(["workers/mail/index.js"])
        self.assertTrue(out["app"])
        self.assertFalse(out["platforms"])

    def test_fleet_json_is_data_on_every_system(self):
        out, _ = decide(["fleet/fleet.json"])
        self.assertTrue(out["app"])
        self.assertFalse(out["platforms"])

    def test_native_shell_needs_every_system(self):
        for f in ("app/tauri/src/oslock.rs", "app/tauri/tauri.conf.json", "app/tauri/capabilities/main.json",
                  "app/tauri/Cargo.toml", "app/tauri/build.rs"):
            out, why = decide([f, "app/web/x.js"])
            self.assertTrue(out["platforms"], f)
            self.assertEqual(why[0][0], f)

    def test_dependencies_and_ci_need_every_system(self):
        for f in ("Cargo.lock", "Cargo.toml", ".github/workflows/app.yml", ".github/changes.py",
                  ".github/tests/test_changes.py"):
            out, _ = decide([f])
            self.assertTrue(out["app"], f)
            self.assertTrue(out["platforms"], f)

    def test_pure_rust_body_change_runs_linux_alone(self):
        out, why = decide([f"{PURE}/src/grid.rs"])
        self.assertTrue(out["app"])
        self.assertFalse(out["platforms"], why)

    def test_rust_with_file_system_or_paths_needs_every_system(self):
        for text in ("use std::fs;", "fn f(p: &Path) {}", "let t = tempfile::tempdir();", "std::env::var(\"X\")",
                     "Command::new(\"git\")", "let now = Instant::now();", "let s = \"a\\r\\n\";",
                     "unsafe { x() }", "#[cfg(target_os = \"macos\")]", "if cfg!(windows) {}"):
            f = f"{PURE}/src/grid.rs"
            out, _ = decide([f], head={f: text})
            self.assertTrue(out["platforms"], text)

    def test_rust_that_had_system_code_before_needs_every_system(self):
        f = f"{PURE}/src/grid.rs"
        out, _ = decide([f], base={f: "#[cfg(unix)]\nfn gone() {}\n"})
        self.assertTrue(out["platforms"])

    def test_android_cfg_alone_is_the_same_on_every_desktop(self):
        f = f"{PURE}/src/grid.rs"
        out, _ = decide([f], head={f: "#[cfg(not(target_os = \"android\"))]\nfn a() {}\nconst D: bool = cfg!(desktop);\n"})
        self.assertFalse(out["platforms"])

    def test_crate_with_code_for_one_system_needs_every_system(self):
        out, why = decide([f"{SYSTEM_CRATE}/src/plain.rs"])
        self.assertTrue(out["platforms"])
        self.assertIn("has code for one system", why[0][1])

    def test_public_api_change_needs_every_system(self):
        f = f"{PURE}/src/grid.rs"
        for line in ("pub fn rows(n: u32) -> u32 {", "pub struct Grid {", "impl Grid {",
                     "#[derive(Clone, Debug)]", "    pub(crate) fn x() {}", "macro_rules! m {"):
            out, _ = decide([f], lines={f: [line]})
            self.assertTrue(out["platforms"], line)

    def test_other_files_of_a_crate_need_every_system(self):
        for f in (f"{PURE}/tests/fixture.json", f"{PURE}/Cargo.toml", f"{PURE}/build.rs", "app/new-thing.txt"):
            out, _ = decide([f])
            self.assertTrue(out["platforms"], f)

    def test_walk_runs_on_linux_unless_it_has_code_for_one_system(self):
        f = "app/tauri/src/walk_movies.rs"
        out, _ = decide([f], head={f: "use std::fs;\n#[cfg(target_os = \"android\")]\nfn a() {}\n"})
        self.assertFalse(out["platforms"])
        out, _ = decide([f], head={f: "#[cfg(windows)]\nfn a() {}\n"})
        self.assertTrue(out["platforms"])
        out, _ = decide(["app/tauri/src/walk.rs"])
        self.assertFalse(out["platforms"])

    def test_one_platform_file_among_web_files_needs_every_system(self):
        out, _ = decide(["app/web/a.js", "app/web/b.css", "app/tauri/src/commands.rs"])
        self.assertTrue(out["platforms"])

    def test_unknown_range_runs_everything(self):
        out, _ = decide(None)
        self.assertTrue(all(out.values()), out)

    def test_android_and_packaging(self):
        out, _ = decide(["app/keystore/src/lib.rs"])
        self.assertTrue(out["android"])
        out, _ = decide(["app/tauri/tauri.conf.json"])
        self.assertTrue(out["packaging"])
        out, _ = decide(["app/clean-linux-video.sh"])
        self.assertTrue(out["packaging"])
        self.assertFalse(out["platforms"])


class Tree(unittest.TestCase):
    """the rules against this repository's own crates"""

    def test_crates_are_found_by_their_longest_folder(self):
        self.assertIn("app/tauri", changes.APP)
        self.assertEqual(changes.crate_of("app/core/src/lib.rs", changes.APP), "app/core")
        self.assertIsNone(changes.crate_of("app/web/app.js", changes.APP))

    def test_the_native_shell_has_code_for_one_system(self):
        self.assertTrue(changes.has_system_code("app/tauri", changes.tree_texts))


class Main(unittest.TestCase):
    def test_a_push_to_main_is_known(self):
        self.assertTrue(changes.main_push({"GITHUB_EVENT_NAME": "push", "GITHUB_REF": "refs/heads/main"}))
        self.assertFalse(changes.main_push({"GITHUB_EVENT_NAME": "pull_request", "GITHUB_REF": "refs/heads/main"}))
        self.assertFalse(changes.main_push({"GITHUB_EVENT_NAME": "push", "GITHUB_REF": "refs/tags/app-v1"}))
        self.assertFalse(changes.main_push({"GITHUB_EVENT_NAME": "push", "GITHUB_REF": "refs/heads/other"}))

    def run_changes(self, env):
        head = subprocess.run(["git", "rev-parse", "HEAD"], capture_output=True, text=True, check=True,
                              cwd=changes.ROOT).stdout.strip()
        env = {k: v for k, v in os.environ.items() if not k.startswith("GITHUB_")} | env
        # an empty range: nothing changed between HEAD and HEAD
        r = subprocess.run([sys.executable, "-B", os.path.join(changes.ROOT, ".github/changes.py"), head, head],
                           capture_output=True, text=True, check=True, env=env, cwd=changes.ROOT)
        return dict(line.split("=", 1) for line in r.stdout.splitlines())

    # the lists (units.py's): every unit and the whole walk, or none
    LISTS = ("units", "app_units", "sections")

    def test_main_runs_everything_whatever_the_range(self):
        out = self.run_changes({"GITHUB_EVENT_NAME": "push", "GITHUB_REF": "refs/heads/main"})
        self.assertEqual({v for k, v in out.items() if k not in self.LISTS}, {"true"}, out)
        self.assertIn("commonty-app", out["units"].split())
        self.assertIn("commonty-storage-core", out["units"].split())
        self.assertEqual(out["sections"], "", "the whole walk")

    def test_a_pull_request_with_nothing_changed_runs_nothing(self):
        out = self.run_changes({"GITHUB_EVENT_NAME": "pull_request", "GITHUB_REF": "refs/pull/1/merge"})
        self.assertEqual({v for k, v in out.items() if k not in self.LISTS}, {"false"}, out)
        self.assertEqual({out[k] for k in self.LISTS}, {""}, out)



class Apt(unittest.TestCase):
    # every apt-get update goes through .github/apt-update.sh, which sets the
    # runner's third-party lists aside first (one answering 403 failed them all)
    def test_no_workflow_updates_apt_lists_itself(self):
        workflows = os.path.join(os.path.dirname(HERE), "workflows")
        for name in sorted(os.listdir(workflows)):
            with open(os.path.join(workflows, name)) as f:
                for n, line in enumerate(f, 1):
                    self.assertNotIn("apt-get update", line, f"{name}:{n} updates apt itself, not through .github/apt-update.sh")

if __name__ == "__main__":
    unittest.main()
