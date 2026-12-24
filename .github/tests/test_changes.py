#!/usr/bin/env python3
# The rules of .github/changes.py: which jobs a pull request's change needs,
# and that main always runs everything. Run: python3 -B .github/tests/test_changes.py
import json
import tempfile
from unittest import mock
import os
import subprocess
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import changes
import importlib.util
spec = importlib.util.spec_from_file_location("vm_order", os.path.join(changes.ROOT, ".github/vm-order.py"))
vm_order = importlib.util.module_from_spec(spec)
spec.loader.exec_module(vm_order)  # noqa: E402
import units  # noqa: E402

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
    def test_the_flake_checks_skip_only_notes_and_proofs(self):
        for f in ("core/git/remote/src/lib.rs", "Cargo.lock", "tests/default.nix", "workers/mail/worker.js",
                  ".github/workflows/os.yml", ".github/changes.py"):
            self.assertTrue(decide([f])[0]["rust_checks"], f)
        for f in ("README.md", "docs/design/ci.md", "proofs/model/a.lean", ".github/workflows/app.yml"):
            self.assertFalse(decide([f])[0]["rust_checks"], f)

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

    def test_a_manifest_or_the_lock_checks_cargo_nix(self):
        for files in (["app/keystore/Cargo.toml"], ["Cargo.lock"], ["Cargo.nix"], ["Cargo.toml"]):
            out, _ = decide(files)
            self.assertTrue(out["cargo_nix"], files)
        out, _ = decide(["app/web/app.css", "core/photos/core/src/lib.rs"])
        self.assertFalse(out["cargo_nix"])

    def test_an_icon_or_the_logo_is_checked(self):
        for f in ("app/logo/logo.svg", "app/tauri/icons/icon.ico", "workers/site/static/icon.svg", "os/installer/splash-efi.png"):
            out, _ = decide([f])
            self.assertTrue(out["cargo_nix"], f)

    def test_the_vm_tests_run_for_all_but_notes_and_proofs(self):
        for files in (["docs/design/ci.md", "README.md", "core/storage/NOTES.md"], ["proofs/code/Foo.lean"]):
            out, _ = decide(files)
            self.assertFalse(out["vm"], files)
        for files in (["core/storage/store/src/lib.rs"], ["os/base/default.nix"], ["tests/ci/queue.sh"],
                      ["app/web/app.css"], ["workers/site/index.js"], ["fleet/fleet.json"], ["flake.lock"],
                      [".github/workflows/vm.yml"], [".github/changes.py"], [".github/tests/test_workflows.py"],
                      # anything under .github: the workflows and scripts decide what runs
                      [".github/workflows/app.yml"], [".github/queue.py"], [".github/vm-plan.py"],
                      [".github/proven.py"], [".github/actions/vm-test/action.yml"], [".github/storage/x.py"],
                      ["docs/design/ci.md", "core/ci/executor/src/vm.rs"]):
            out, _ = decide(files)
            self.assertTrue(out["vm"], files)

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


class Part(unittest.TestCase):
    """a bug fix confined to one part (PARTS)"""
    FIX = ["core/storage/store/src/catalog.rs", "core/storage/store/src/client.rs", "core/storage/store/tests/devices.rs"]

    def test_only_a_part_s_own_sources_and_tests_are_that_part(self):
        self.assertEqual(changes.part_of(self.FIX), "storage")
        self.assertEqual(changes.part_of(self.FIX + ["core/storage/NOTES.md", "docs/design/ci.md"]), "storage")
        for other in ["core/storage/store/Cargo.toml", "core/storage/store/api.txt", "core/storage/store/build.rs",
                      "core/storage/store/tests/contract.rs", "core/storage/store/tests/chains.json",
                      "core/storage/package.nix", "Cargo.lock", ".github/changes.py", "tests/storage/boxes.py",
                      "core/network/src/lib.rs", "core/transport/src/lib.rs", "workers/storage/worker.js",
                      "something/new.rs"]:
            self.assertIsNone(changes.part_of(self.FIX + [other]), other)
        for nothing in [None, [], ["docs/design/ci.md"]]:
            self.assertIsNone(changes.part_of(nothing), nothing)

    def test_every_part_names_what_is_there(self):
        names, deps = changes.units.graph()
        vm = vm_order.checks(open(os.path.join(changes.ROOT, "tests/default.nix")).read())
        for part in changes.PARTS.values():
            for d in part["dirs"]:
                self.assertIn(d, deps)
            self.assertLessEqual(set(part["units"] + part["covered"]), set(names.values()))
            self.assertLessEqual(set(part["vm"]), {n for n, is_vm in vm.items() if is_vm})
            self.assertIn("whole", part["vm"], "one whole box")
            for check in part["checks"]:
                self.assertIn(check, vm)
        # what storage.yml tests is what it is said to cover
        workflow = open(os.path.join(changes.ROOT, ".github/workflows/storage.yml")).read()
        for unit in changes.PARTS["storage"]["covered"]:
            self.assertIn(f"-p {unit} ", workflow)

    def test_the_outputs_of_a_part_s_fix(self):
        with tempfile.TemporaryDirectory() as d:
            out = os.path.join(d, "out")
            env = {"GITHUB_OUTPUT": out, "CHANGES_TREE": "true", "GITHUB_REF": "refs/heads/queue/1",
                   "GITHUB_EVENT_NAME": "workflow_dispatch"}
            with mock.patch.dict(os.environ, env), mock.patch.object(changes, "changed", return_value=self.FIX), \
                    mock.patch.object(changes, "show", return_value=""), mock.patch.object(changes, "diff_lines", return_value=[]), \
                    mock.patch.object(sys, "argv", ["changes.py", "a", "b"]), mock.patch("sys.stderr"):
                changes.main()
            got = dict(line.split("=", 1) for line in open(out).read().splitlines())
        self.assertEqual(got["part"], "storage")
        self.assertEqual(got["units"].split(), ["commonty-app-device", "commonty-storage"])
        self.assertEqual(got["app_units"], "")
        self.assertEqual((got["rust_checks"], got["android"], got["walk"]), ("false", "false", "false"))
        self.assertEqual((got["storage"], got["vm"]), ("true", "true"))
        self.assertIn("storage-boxes", got["vm_only"].split())
        self.assertEqual(got["part_checks"], ".#checks.x86_64-linux.storage-released")

    def test_the_vm_tests_of_a_part_alone(self):
        def order(only):
            env = dict(os.environ, VM_ONLY=only, VM_TIMES="{}")
            return subprocess.run([sys.executable, "-B", os.path.join(changes.ROOT, ".github/vm-order.py")],
                                  capture_output=True, text=True, env=env)
        got = dict(line.split("=", 1) for line in order("whole storage-boxes").stdout.splitlines())
        self.assertEqual(sorted(json.loads(got["checks"])), ["storage-boxes", "whole"])
        self.assertTrue(json.loads(got["windows"]))
        self.assertNotEqual(order("no-such-test").returncode, 0)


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
    LISTS = ("units", "app_units", "sections", "part", "covered", "vm_only", "part_checks")

    def test_main_runs_everything_whatever_the_range(self):
        out = self.run_changes({"GITHUB_EVENT_NAME": "push", "GITHUB_REF": "refs/heads/main"})
        # every job
        self.assertEqual({v for k, v in out.items() if k not in self.LISTS}, {"true"}, out)
        self.assertIn("commonty-app", out["units"].split())
        self.assertIn("commonty-storage-core", out["units"].split())
        self.assertEqual(out["sections"], "", "the whole walk")
        self.assertEqual({out[k] for k in ("part", "covered", "vm_only", "part_checks")}, {""}, "nothing narrowed")

    def test_a_queue_run_with_nothing_changed_runs_nothing(self):
        out = self.run_changes({"GITHUB_EVENT_NAME": "workflow_dispatch", "GITHUB_REF": "refs/heads/queue/1",
                                "CHANGES_TREE": "true"})
        self.assertEqual({v for k, v in out.items() if k not in self.LISTS}, {"false"}, out)
        self.assertEqual({out[k] for k in self.LISTS}, {""}, out)



class AppPlan(unittest.TestCase):
    # app.yml's plan step: the queue's run is the only run a pull request
    # gets, so it runs everything the change needs, a Linux bundle for a
    # change to the packaging included (once left to the pull request's own)
    def outputs(self, **over):
        with open(os.path.join(os.path.dirname(HERE), "workflows", "app.yml")) as f:
            text = f.read()
        plan = text[text.index("      - id: plan"):]
        run = plan[plan.index("        run: |"):]
        script = run[:run.index("\n\n")].replace("$GITHUB_OUTPUT", "/dev/null")
        env = {"APP": "true", "PLATFORMS": "true", "ANDROID": "true", "PACKAGING": "true", "QUEUE": "true",
               "OFF_MAIN": "true", "TESTS": "true", "MAIN": "false", "APP_TAG": "false", "DISPATCH": "false",
               "LINUX_PROVEN": "false", "WALK_PROVEN": "false", "PLATFORMS_PROVEN": "false", "ANDROID_PROVEN": "false",
               # a unit to test and a section to walk (units.py)
               "UNITS": "commonty-app", "WALK": "true"}
        body = "\n".join(l[10:] for l in script.splitlines()[1:])
        r = subprocess.run(["bash", "-c", body], env=dict(env, **over), capture_output=True, text=True, check=True)
        return dict(l.split("=", 1) for l in r.stdout.split())

    def test_the_queue_runs_what_the_change_needs(self):
        self.assertEqual(self.outputs(), {"run_linux": "true", "run_walk": "true", "run_platforms": "true",
                                          "run_android": "true", "run_bundle": "true", "run_lint": "true"})
        self.assertEqual(self.outputs(PACKAGING="false")["run_bundle"], "false")
        # Windows' lint runs where Windows' tests do, and not where main only
        # builds a proven tree for its cache
        self.assertEqual(self.outputs(PLATFORMS="false")["run_lint"], "false")
        self.assertEqual(self.outputs(PLATFORMS_PROVEN="true")["run_lint"], "false")
        self.assertEqual(self.outputs(OFF_MAIN="false", TESTS="false", MAIN="true", PLATFORMS_PROVEN="true")["run_lint"], "false")
        self.assertEqual(self.outputs(PLATFORMS="false")["run_platforms"], "false")

    def test_a_proven_tree_skips_its_jobs_off_main(self):
        out = self.outputs(LINUX_PROVEN="true", PLATFORMS_PROVEN="true")
        self.assertEqual((out["run_linux"], out["run_platforms"]), ("false", "false"))

    def test_main_tests_only_in_a_full_run(self):
        # main's cache builds run no walk; a full run by hand (a dispatch on
        # main with no base) skips nothing, not even a proven tree's job
        cache = self.outputs(OFF_MAIN="false", TESTS="false", MAIN="true", QUEUE="false", ANDROID_PROVEN="true")
        self.assertEqual((cache["run_walk"], cache["run_android"]), ("false", "false"))
        full = self.outputs(OFF_MAIN="false", TESTS="true", MAIN="true", QUEUE="false", DISPATCH="true",
                            LINUX_PROVEN="true", WALK_PROVEN="true", PLATFORMS_PROVEN="true", ANDROID_PROVEN="true")
        self.assertEqual(full, {"run_linux": "true", "run_walk": "true", "run_platforms": "true",
                                "run_android": "true", "run_bundle": "true", "run_lint": "true"})

    def test_the_workflow_reads_no_pull_request_labels(self):
        with open(os.path.join(os.path.dirname(HERE), "workflows", "app.yml")) as f:
            text = f.read()
        for word in ("QUEUED", "PR_NUMBER", "pull-requests: read"):
            self.assertNotIn(word, text)


class Apt(unittest.TestCase):
    # every apt install goes through .github/apt-install.sh: it updates from
    # Ubuntu's lists alone (a third party's answering 403 failed them all) and
    # does not wait out a stalled mirror
    def test_no_workflow_installs_with_apt_itself(self):
        github = os.path.dirname(HERE)
        files = [os.path.join(d, f) for d, _, names in os.walk(github) for f in names if f.endswith(".yml")]
        for path in sorted(files):
            with open(path) as f:
                for n, line in enumerate(f, 1):
                    for own in ("apt-get update", "apt-get install", "apt install"):
                        self.assertNotIn(own, line, f"{path}:{n} runs apt itself, not through .github/apt-install.sh")

    def test_a_release_never_reads_the_kept_packages(self):
        with open(os.path.join(os.path.dirname(HERE), "workflows", "release.yml")) as f:
            self.assertNotIn("actions/apt", f.read())

class CiWindows(unittest.TestCase):
    # os.yml checks core/ci's Windows crates only when a change reaches them
    def test_only_a_change_that_reaches_core_ci_s_windows_crates(self):
        names, deps = units.graph()
        self.assertTrue(changes.ci_windows(None, deps))
        self.assertTrue(changes.ci_windows(["core/ci/executor/src/vm.rs"], deps))
        self.assertTrue(changes.ci_windows(["Cargo.lock"], deps))
        self.assertTrue(changes.ci_windows([".github/workflows/os.yml"], deps))
        # a crate the executor depends on
        dep = sorted(deps["core/ci/executor"])[0]
        self.assertTrue(changes.ci_windows([f"{dep}/src/lib.rs"], deps), dep)
        self.assertFalse(changes.ci_windows(["app/web/screens/home.js", "docs/design/ci.md"], deps))
        self.assertFalse(changes.ci_windows(["core/photos/core/src/lib.rs"], deps))


if __name__ == "__main__":
    unittest.main()
