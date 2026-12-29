#!/usr/bin/env python3
# The rules of .github/changes.py: what a run needs, and that an earlier pass
# counts only for the same inputs, in a run of this repository.
# Run: python3 -B .github/tests/test_changes.py
import glob
import json
import os
import re
import sys
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import changes  # noqa: E402
import units  # noqa: E402

NOW, THEN, BASE = "c" * 40, "a" * 40, "b" * 40
QUEUE, MAIN = "refs/heads/queue/7", "refs/heads/main"


def run(number, sha=THEN, title="", branch="main", repo=1):
    return {"id": number, "head_sha": sha, "display_title": title, "head_branch": branch,
            "head_repository": {"id": repo}, "repository": {"id": 1}}


class Case(unittest.TestCase):
    def plan(self, workflow, files=None, runs=(), jobs=None, since=(), before=None, ref=MAIN, event="workflow_dispatch", only=""):
        """A run of NOW: a complete one, or of a change to files; runs is
        GitHub's record, jobs each run's {name: conclusion}, since what
        differs from THEN, before what THEN's own run was of"""
        def between(a, b):
            return {(BASE, NOW): files, (THEN, NOW): None if since is None else list(since), (BASE, THEN): before}[(a, b)]

        def gh(path, key):
            if key == "workflow_runs":
                return [{**r, "display_title": r["display_title"] or workflow} for r in runs]
            return [{"name": n, "conclusion": c} for n, c in (jobs or {})[int(path.split("/")[2])].items()]

        units_of = changes.units_of.__wrapped__
        with mock.patch.object(changes, "between", between), mock.patch.object(changes, "gh", gh), \
                mock.patch.object(changes, "units_of", units_of), mock.patch.object(changes, "git", lambda *a: ""):
            base = BASE if files is not None else ""
            return changes.plan(workflow, base, NOW, event, QUEUE if base and ref == MAIN and event == "workflow_dispatch" and not only else ref, only)


class Desktop(unittest.TestCase):
    def test_a_core_change_for_windows_with_a_page_change_tests_every_desktop_unit(self):
        # app/core runs for its page audits only: it does not stand in for the
        # desktop units the Windows-only core change reaches
        plan = units.plan(["core/storage/store/src/lib.rs", "app/web/kit/tip.js"], changes.NAMES, changes.DEPS)
        self.assertIn("commonty-app-core", plan["audits"])
        self.assertEqual(sorted(changes.desktop_units(plan)), sorted(changes.DESKTOP))
        with mock.patch.object(changes, "git", lambda _, what: "#[cfg(windows)]\nfn f() {" + what[0] + "}"):
            self.assertTrue(changes.platform_change(["core/storage/store/src/lib.rs", "app/web/kit/tip.js"], BASE, NOW))

    def test_a_desktop_change_with_a_page_change_tests_that_unit_and_the_audits(self):
        plan = units.plan(["app/photos/src/photos.rs", "app/web/kit/tip.js"], changes.NAMES, changes.DEPS)
        self.assertEqual(sorted(changes.desktop_units(plan)), ["commonty-app-core", "commonty-app-photos"])


def there(f):
    with open(os.path.join(changes.ROOT, f)) as t:
        return t.read()


class Shared(unittest.TestCase):
    """A file all the app's jobs share counts for what differs in it"""

    def app(self, edits, more=()):
        """The plan of a change of files' texts, {file: (old, new)}, and of other files"""
        def git(_, what):
            commit, f = what.split(":")
            text = there(f)
            if commit == NOW and f in edits:
                self.assertIn(edits[f][0], text, f)
                text = text.replace(*edits[f], 1)
            return text
        with mock.patch.object(changes, "git", git), mock.patch.object(changes, "gh", lambda *a: []), \
                mock.patch.object(changes, "between", lambda *a: [*edits, *more]), \
                mock.patch.object(changes, "units_of", changes.units_of.__wrapped__):
            out = changes.app(BASE, NOW, "test", "workflow_dispatch")
        walk = {s for m in json.loads(out["walk"]) for s in m["sections"].split(",")} - {"shell"}
        return {**out, "linux": out["linux"].split(), "walk": walk, "platforms": json.loads(out["platforms"])}

    def everything(self, out):
        self.assertEqual(set(out["linux"]) | set(changes.STORAGE), set(changes.NAMES.values()))
        self.assertEqual(out["walk"], set(units.SECONDS))
        self.assertEqual(out["platforms"][0]["units"].split(), changes.DESKTOP)
        self.assertTrue(out["lint"] and out["android"])

    def test_a_job_of_the_workflow_starts_itself(self):
        yml = changes.APP_YML
        walk = self.app({yml: ("run: ./check-native-ui.sh", "run: ./check-native-ui.sh all")})
        self.assertEqual((walk["walk"], walk["linux"], walk["platforms"], walk["android"]), (set(units.SECONDS), [], [], False))
        # the app they walk is built in a job of its own
        built = self.app({yml: ("commonty-app commonty-cli git-remote-commonty", "commonty-app  commonty-cli git-remote-commonty")})
        self.assertEqual((built["walk"], built["linux"], built["platforms"], built["android"]), (set(units.SECONDS), [], [], False))
        mac = self.app({yml: ("commonty-app --smoke", "commonty-app --smoke x")})
        self.assertEqual((mac["walk"], mac["linux"], mac["platforms"][0]["units"].split()), (set(), [], changes.DESKTOP))
        android = self.app({yml: ("--target aarch64-linux-android --lib", "--target aarch64-linux-android --lib -v")})
        self.assertEqual((android["walk"], android["linux"], android["platforms"], android["android"]), (set(), [], [], True))
        # with another change, both
        both = self.app({yml: ("commonty-app --smoke", "commonty-app --smoke x")}, ["app/web/screens/music/music.js"])
        self.assertEqual((both["walk"], both["linux"]), ({"home", "music"}, ["commonty-app-core"]))
        # what they share, the plan's own job, or one this does not know: all
        for edit in (("CARGO_TERM_COLOR: always", "CARGO_TERM_COLOR: never"), ("changes.py app\n", "changes.py app \n"),
                     ("\n  walk:\n", "\n  new:\n    runs-on: x\n  walk:\n")):
            self.everything(self.app({yml: edit}))

    def test_how_a_machine_is_set_up_is_tried_on_linux(self):
        out = self.app({}, [".github/actions/cargo-cache/cache.py"])
        self.assertEqual((set(out["linux"]) | set(changes.STORAGE), out["android"]), (set(changes.NAMES.values()), True))

    def test_every_job_of_the_workflow_is_known(self):
        jobs = set(re.findall(r"(?m)^  ([\w-]+):$", there(changes.APP_YML).partition("\njobs:\n")[2]))
        self.assertEqual(jobs, changes.APP_JOBS | {"changes", "app-required", "caches", "mac"})

    def test_a_step_of_the_walk_walks_its_section(self):
        rs = changes.WALK_RS
        for step, sections in {"Music": {"music"}, "GitHome": {"git"}, "VideoHevc": {"photos"}, "Docs": set(), "ForgotPin": set(), "PhonePhotos": {"photos"},
                               "SettingsAccount": {"settings", "org"}}.items():
            out = self.app({rs: (f'        s("{step}", "', f'        s("{step}", " ')})
            self.assertEqual(out["walk"], sections | {"home"}, step)
            self.assertEqual((out["linux"], out["platforms"]), (["commonty-app"], []), step)
        # the shell's steps, a table, a helper, the walk itself: all
        for edit in (('        s("Login", "', '        s("Login", " '), ('("Music", "music")', '("Music", "movies")'),
                     ('window.__w = {', 'window.__w = { '), ("fn total() -> usize {", "fn total() -> usize { ")):
            self.assertEqual(self.app({rs: edit})["walk"], set(units.SECONDS), edit)

    def test_the_lock_starts_the_crates_that_use_what_changed(self):
        lock = there("Cargo.lock")

        def ours(name):
            return re.search(rf'(?ms)^name = "{name}"\nversion = "[^"]*"\ndependencies = \[\n', lock)[0]

        def outside(name):
            return re.search(rf'(?ms)^name = "{name}"\nversion = "[^"]*"\nsource = .*?checksum = "', lock)[0]
        one = self.app({"Cargo.lock": (ours("commonty-app-music"), ours("commonty-app-music") + ' "commonty-app-photos",\n')})
        self.assertIn("commonty-app-music", one["linux"])
        self.assertIn("commonty-app", one["linux"])
        self.assertNotIn("commonty-app-mail", one["linux"])
        self.assertEqual(one["walk"], {"home", "music"})
        self.assertEqual(one["platforms"][0]["os"], "windows-latest")
        # what they are all built from
        all_of = self.app({"Cargo.lock": (outside("serde_core"), outside("serde_core") + "0")})
        self.assertLess(80, len(all_of["linux"]))
        self.assertEqual(all_of["walk"], set(units.SECONDS))
        # a new member starts itself; what all are built with, and a compiler, all
        self.everything(self.app({"Cargo.toml": ("[profile.", "[profile.none]\nopt-level = 1\n[profile.")}))
        self.everything(self.app({}, ["rust-toolchain.toml"]))

    def test_a_page_starts_its_screen_and_the_audits_alone(self):
        for screen in ("passwords", "music", "photos"):
            out = self.app({}, [f"app/web/screens/{screen}/{screen}.js"])
            self.assertEqual((out["walk"], out["linux"], out["app_build"], out["platforms"], out["lint"], out["android"]),
                             ({"home", screen}, ["commonty-app-core"], False, [], "", False))

    def test_what_a_desktop_system_runs_starts_them(self):
        for f in ("app/tauri/tauri.conf.json", "app/tauri/src/smoke.rs", "app/tauri/src/doortest.rs", "app/tauri/capabilities/main.json"):
            self.assertEqual([p["os"] for p in self.app({}, [f])["platforms"]], ["windows-latest"], f)


class Asked(Case):
    def test_a_complete_run_asks_for_everything(self):
        app = self.plan("app")
        self.assertEqual(set(app["linux"].split()) | set(changes.STORAGE), set(changes.NAMES.values()))
        self.assertEqual(sorted(s for m in json.loads(app["walk"]) for s in m["sections"].split(",")), sorted(units.SECONDS))
        self.assertEqual([p["os"] for p in json.loads(app["platforms"])], ["windows-latest", "macos-latest", "macos-15-intel"])
        for p in json.loads(app["platforms"]):
            self.assertEqual(p["units"].split(), changes.DESKTOP)
        self.assertEqual((app["mode"], app["android"]), ("test", "true"))
        for wf in ("os", "storage", "proofs"):
            self.assertEqual(set(self.plan(wf).values()), {"test", "true"}, wf)
        vm = self.plan("vm")
        asked = [t["check"] for t in json.loads(vm["vm"])]
        self.assertEqual(sorted(set(asked)), sorted(n for n in changes.tests() if not n.startswith("ci-vm-windows") and n != changes.IMAGE))

    def test_the_full_image_is_tested_for_what_it_is_made_from_alone(self):
        def asked(*files):
            return [t["check"] for t in json.loads(self.plan("vm", list(files))["vm"])]

        for f in changes.IMAGE_READS:
            self.assertTrue(units.os.path.exists(units.os.path.join(units.ROOT, f)), f)
            self.assertIn(changes.IMAGE, asked(f))
        for f in ("core/ci/executor/src/main.rs", "flake.lock", ".github/vm-plan.py"):
            self.assertNotIn(changes.IMAGE, asked(f), f)

    def test_notes_start_nothing(self):
        files = ["docs/design/ci.md", "proofs/README.md"]
        app = self.plan("app", files)
        self.assertEqual((app["linux"], app["walk"], app["platforms"], app["lint"], app["android"]), ("commonty-monty-docs", "[]", "[]", "", "false")
                         if "commonty-monty-docs" in app["linux"] else ("", "[]", "[]", "", "false"))
        self.assertEqual(self.plan("vm", files)["vm"], "[]")
        self.assertEqual(self.plan("storage", files)["tests"], "false")

    def test_storage_starts_its_own_tests_and_no_screen(self):
        files = ["core/storage/store/src/lib.rs"]
        self.assertEqual(self.plan("storage", files)["tests"], "true")
        app = self.plan("app", files)
        self.assertEqual((app["linux"], app["platforms"], app["walk"]), ("", "[]", "[]"))
        asked = [t["check"] for t in json.loads(self.plan("vm", files)["vm"])]
        self.assertIn("storage-boxes", asked)
        self.assertNotIn("storage-mixed", asked)
        self.assertTrue(all(changes.tests()[t] == "storage" for t in asked), asked)

    def test_a_long_vm_test_starts_for_its_own_files(self):
        asked = [t["check"] for t in json.loads(self.plan("vm", ["tests/storage/storage-mixed.py"])["vm"])]
        self.assertIn("storage-mixed", asked)

    def test_a_file_no_area_names_starts_every_vm_test_but_the_long(self):
        asked = {t["check"] for t in json.loads(self.plan("vm", ["flake.lock"])["vm"])}
        self.assertEqual(asked, {n for n in changes.tests() if not n.startswith("ci-vm-windows")} - {*changes.LONG, changes.IMAGE})

    def test_a_moved_pin_starts_the_vm_tests_that_read_it(self):
        """A plain source's pin (flake.nix, flake.lock) counts by the Nix files that name it"""
        def read(f):
            with open(os.path.join(changes.ROOT, f)) as t:
                return t.read()

        real, there = changes.git, {f: read(f) for f in ("flake.nix", "flake.lock")}

        def asked(name, also=lambda f, text: text):
            pin = json.loads(there["flake.lock"])["nodes"][name]["locked"]["rev"]

            # this input alone: another may be at the same commit
            def moved(f, text):
                if f == "flake.nix":
                    return re.sub(rf'(?m)^( *{name}\.url = .*){pin}', rf"\g<1>{'0' * 40}", text)
                lock = json.loads(text)
                lock["nodes"][name] = json.loads(json.dumps(lock["nodes"][name]).replace(pin, "0" * 40))
                return json.dumps(lock, indent=2) + "\n"

            def git(*args):
                if args[0] == "ls-tree":
                    return real("ls-files")
                commit, _, f = args[-1].partition(":")
                if args[0] != "show" or commit not in (BASE, NOW):
                    return real(*args)
                text = there.get(f) or read(f)
                return text if commit == BASE else also(f, moved(f, text) if f in there else text)

            with mock.patch.object(changes, "git", git), mock.patch.object(changes, "gh", lambda path, key: []), \
                    mock.patch.object(changes, "between", lambda a, b: ["flake.nix", "flake.lock"]):
                return {t["check"] for t in json.loads(changes.vm(BASE, NOW)["vm"])}

        self.assertEqual(asked("controller"), set())
        folders = changes.tests()
        self.assertEqual({folders[t] for t in asked("released")}, {"storage", "network", "control"})
        # another input, or anything else of the flake's: all
        self.assertGreater(len(asked("nixpkgs")), 40)
        self.assertGreater(len(asked("controller", lambda f, text: text + "\n# more\n" if f == "flake.nix" else text)), 40)
        # tests/default.nix itself gives none to a VM test
        shared, _, own = re.sub(r"(?m)#.*$", "", read("tests/default.nix")).partition("\nin\n{\n")
        self.assertNotRegex(shared, r"inputs\.(controller|released)")
        readers = [d for d in re.split(r"(?m)^  (?=[\w-]+ =)", own) if re.search(r"inputs\.(controller|released)|\(inputs\) released", d)]
        self.assertEqual([re.match(r"[\w-]+", d)[0] for d in readers], ["control-way-back"])

    def test_a_screen_starts_no_vm_test(self):
        for f in ("app/web/screens/music/music.js", "app/music/src/music.rs", "core/music/core/src/archive.rs", "core/photos/render/src/edit.rs",
                  "tests/web/photos_editor.test.mjs", "tests/kit/icon-lines.sh", "tests/no-addresses.sh"):
            self.assertEqual(self.plan("vm", [f])["vm"], "[]", f)
        self.assertNotEqual(self.plan("vm", ["tests/lib/installed.py"])["vm"], "[]")
        # and no VM test reads a folder that starts none
        areas, folders = {*changes.tests().values()}, set(os.listdir(f"{changes.ROOT}/tests"))
        for f in glob.glob(f"{changes.ROOT}/tests/*/*.nix"):
            if f.split("/")[-2] in areas:
                with open(f) as t:
                    self.assertLessEqual(folders & set(re.findall(r"\.\./([\w-]+)/", t.read())), areas | {"lib"}, f)

    def test_a_crate_counts_by_the_boxes_built_from_it(self):
        crates = changes.boxes()[0]
        with open(os.path.join(changes.ROOT, "core/rust.nix")) as t:
            shipped = re.findall(r'"([\w-]+)"', re.search(r"(?s)shipped = \[(.*?)\]", t.read())[1])
        self.assertLessEqual({changes.DIRS[n] for n in shipped}, crates)
        self.assertNotIn("core/photos/render", crates)
        self.assertEqual(changes.areas(["core/photos/render/Cargo.toml", "core/photos/render/src/edit.rs"]), set())
        # in a box, and no area of its own: those of the crates built from it
        self.assertNotIn("core/power", changes.AREAS)
        self.assertLessEqual({"access", "control"}, changes.areas(["core/power/src/lib.rs"]))
        # nothing says where it belongs
        for f in ("core/none/src/lib.rs", "os/none.nix", "rust-toolchain.toml", "none.txt"):
            self.assertIsNone(changes.areas(["core/photos/render/src/edit.rs", f]), f)

    def test_what_starts_nothing_in_a_box_is_in_no_vm_test(self):
        for path in [p for p, a in changes.AREAS.items() if not a and p.startswith("core/")]:
            for f in glob.glob(f"{changes.ROOT}/tests/*/*.nix"):
                if f.split("/")[-2] in {*changes.tests().values()} | {"lib"}:
                    with open(f) as t:
                        self.assertNotRegex(t.read(), rf"\b{path.split('/')[1]}\b", f)

    def test_the_lock_counts_by_what_a_box_uses_of_it(self):
        there = {}
        for f in changes.SHARED[:2]:
            with open(os.path.join(changes.ROOT, f)) as t:
                there[f] = t.read()

        def git(_, what):
            commit, f = what.split(":")
            if f in there:
                return to[f] if commit == NOW else there[f]
            with open(os.path.join(changes.ROOT, f)) as t:
                return t.read()

        def package(name):
            return re.search(rf'(?ms)^\[\[package\]\]\nname = "{name}"\nversion = "[^"]*"\nsource = .*?checksum = "', there["Cargo.lock"])[0]

        def reached(f, old, new):
            to.update(there)
            to[f] = there[f].replace(old, new, 1)
            self.assertNotEqual(to[f], there[f])
            with mock.patch.object(changes, "git", git):
                return changes.shared(BASE, NOW, changes.boxes()[0])

        to = {}
        # the window's own, then one every box has
        tao, serde = package("tao"), package("serde_core")
        self.assertEqual(reached("Cargo.lock", tao, tao + "0"), set())
        self.assertLessEqual({"core/cli", "core/storage/net"}, reached("Cargo.lock", serde, serde + "0"))
        # a new member is no box's; what all are built with is
        self.assertEqual(reached("Cargo.toml", "members = [", 'members = [\n    "core/none",'), set())
        self.assertIsNone(reached("Cargo.toml", "[profile.", "[profile.none]\nopt-level = 1\n[profile."))
        # not to be read: any
        with mock.patch.object(changes, "git", lambda *a: ""):
            self.assertIsNone(changes.shared(BASE, NOW, changes.boxes()[0]))
        with mock.patch.object(changes, "shared", lambda *a, **k: set()):
            self.assertEqual(self.plan("vm", ["Cargo.toml", "Cargo.lock", "Cargo.nix"])["vm"], "[]")
        self.assertNotEqual(self.plan("vm", ["Cargo.lock"])["vm"], "[]")
        # Cargo.nix is made from the two; alone it is another crate2nix's
        self.assertNotEqual(self.plan("vm", ["Cargo.nix"])["vm"], "[]")
        self.assertEqual(self.plan("vm", ["Cargo.nix", "app/music/Cargo.toml"])["vm"], "[]")

    def test_a_test_added_or_changed_in_the_list_starts_alone(self):
        text = ('{ pkgs }: let\n  shared = 1;\nin\n{\n  # a check\n  site = pkgs.runCommand "site" { } "true";\n'
                '  git-vm = vm "git" "git-vm" { };\n  storage-mixed = vm "storage" "mixed" { timeout = 1; };\n}\n')

        def asked(old, new):
            to = text.replace(old, new)
            self.assertNotEqual(to, text)

            def redefined(base, head, real=changes.redefined):
                with mock.patch.object(changes, "git", lambda _, what: text if what.startswith(BASE) else to):
                    return real(base, head)

            with mock.patch.object(changes, "redefined", redefined):
                return sorted(t["check"] for t in json.loads(self.plan("vm", ["tests/default.nix"])["vm"]))

        self.assertEqual(asked('# a check\n  site = pkgs.runCommand "site" { } "true"', '# the check\n  site = pkgs.runCommand "site" { } "false"'), [])
        self.assertEqual(asked("timeout = 1", "timeout = 2"), ["storage-mixed"])
        self.assertEqual(asked("  git-vm =", '  mail-vm = vm "mail" "mail-vm" { };\n  git-vm ='), ["mail-vm"])
        self.assertGreater(len(asked("shared = 1", "shared = 2")), 40)

    def test_a_queued_change_is_compared_with_what_it_changes(self):
        asked = json.loads(self.plan("vm", ["core/git/src/lib.rs"])["vm"])
        self.assertEqual([t["same"] for t in asked], [[BASE]] * len(asked))
        # not where how a test runs changed
        self.assertEqual(json.loads(self.plan("vm", [".github/vm-plan.py"])["vm"])[0]["same"], [])

    def test_a_test_in_parts_runs_part_by_part(self):
        text = open(os.path.join(changes.ROOT, "tests/updates/releases-switch.py")).read()
        parts = re.findall(r'"([\w-]+)": ', text[text.index("run_parts({"):])
        got = changes.parts_of(["releases-switch", "git-vm"], changes.tests())
        self.assertEqual(got, [{"name": f"releases-switch ({p})", "check": "releases-switch", "part": p} for p in parts]
                         + [{"name": "git-vm", "check": "git-vm", "part": ""}])

    def test_a_crate_only_its_package_names_is_in_a_box(self):
        # core/accounts/package.nix has it, asked for as the flake's `accounts`
        self.assertIn("core/accounts/mailtest", changes.boxes()[0])
        self.assertNotIn("app/tauri", changes.boxes()[0])

    def test_what_no_vm_test_is_made_from(self):
        out = ["app/web/screens/music/music.js", "app/music/src/music.rs", "app/tauri/src/walk.rs", "core/music/core/src/archive.rs",
               "docs/design/ci.md", ".github/workflows/app.yml", "proofs/README.md"]
        made = ["app/web/screens/git/git.js", "app/web/kit/tip.js", "app/site/index.html", "app/web/app.css", "app/tauri/Cargo.toml", "app/git-site.nix",
                "core/git/src/lib.rs", "core/storage/store/src/lib.rs", "flake.lock", "Cargo.lock", "Cargo.nix", "tests/git/git-vm.py",
                "tests/lib/installed.py", "os/base/access/default.nix", "fleet/fleet.json", *changes.VM_JOB, "a/new/folder.rs"]
        self.assertEqual(changes.unread(out + made), out)

    def test_every_area_is_a_folder_of_tests(self):
        for path, areas in changes.AREAS.items():
            self.assertTrue(os.path.exists(os.path.join(changes.ROOT, path)), path)
            self.assertLessEqual(set(areas), set(changes.tests().values()), path)
        self.assertLessEqual(set(changes.LONG), set(changes.tests()))

    def test_main_builds_caches_and_tests_nothing(self):
        for kw in ({"event": "push"}, {"event": "schedule"}):
            app = self.plan("app", **kw)
            self.assertEqual((app["mode"], app["walk"], app["lint"]), ("cache", "[]", ""))
        self.assertNotIn("macos", self.plan("app", event="push")["platforms"])
        self.assertEqual([p["os"] for p in json.loads(self.plan("app", event="schedule")["platforms"])], ["macos-15-intel"])
        # the queue's dispatch after a merge says a base; a complete run none
        self.assertEqual(changes.plan("storage", BASE, NOW, ref=MAIN)["mode"], "cache")
        self.assertEqual(self.plan("storage")["mode"], "test")

    def test_a_base_is_a_full_commit_id(self):
        for base in ("main", "a" * 12, "A" * 40, "a" * 40 + "\nx"):
            with self.assertRaises(SystemExit):
                changes.plan("os", base, NOW, ref=QUEUE)

    def test_every_path_a_job_reads_is_there(self):
        for jobs in (*changes.JOBS.values(), {"vm": changes.VM_JOB, "plan": changes.PLAN}):
            for job, paths in jobs.items():
                for p in set(paths) - set(changes.RUST):
                    self.assertTrue(os.path.exists(os.path.join(changes.ROOT, p)), f"{job}: {p}")


class Passed(Case):
    """An earlier pass stands for the same inputs, and for nothing else"""

    def storage(self, **kw):
        kw = {"runs": [run(1)], "jobs": {1: {"tests (false)": "success", "tests (true)": "success"}}, **kw}
        return self.plan("storage", **kw)["tests"]

    def test_a_pass_on_the_same_inputs_is_not_run_again(self):
        self.assertEqual(self.storage(), "false")
        self.assertEqual(self.storage(since=["app/web/app.js", "docs/design/ci.md"]), "false")
        # wherever it ran in this repository: the queue, a branch, a tag
        for branch in ("queue/7", "some-branch", "app-v0.14"):
            self.assertEqual(self.storage(runs=[run(1, branch=branch)]), "false", branch)

    def test_any_doubt_runs_it(self):
        for why, kw in {
            "an input changed": {"since": ["core/storage/store/src/lib.rs"]},
            "its workflow changed": {"since": [".github/workflows/storage.yml"]},
            "the plan changed": {"since": [".github/changes.py"]},
            "a commit GitHub does not give": {"since": None},
            "a fork's run": {"runs": [run(1, repo=2)]},
            "main's cache build": {"runs": [run(1, title=f"storage queue/base {BASE}")]},
            "one of the matrix failed": {"jobs": {1: {"tests (false)": "success", "tests (true)": "failure"}}},
            "cancelled": {"jobs": {1: {"tests (false)": "success", "tests (true)": "cancelled"}}},
            "skipped": {"jobs": {1: {"tests": "skipped"}}},
            "still going": {"jobs": {1: {"tests (false)": "success", "tests (true)": None}}},
            "no record": {"runs": []},
        }.items():
            self.assertEqual(self.storage(**kw), "true", why)

    def test_the_newest_result_decides(self):
        ok, bad = {"tests (true)": "success"}, {"tests (true)": "failure"}
        self.assertEqual(self.storage(runs=[run(1), run(2)], jobs={1: ok, 2: bad}), "true")
        self.assertEqual(self.storage(runs=[run(1), run(2)], jobs={1: bad, 2: ok}), "false")
        # one that left the job out says nothing
        self.assertEqual(self.storage(runs=[run(1), run(2)], jobs={1: ok, 2: {"tests": "skipped"}}), "false")

    def test_a_queue_run_vouches_only_for_the_units_it_tested(self):
        kw = {"runs": [run(1, branch="queue/7", title=f"app queue/base {BASE}")], "jobs": {1: {"linux": "success"}}}
        linux = self.plan("app", before=["app/git/src/lib.rs"], **kw)["linux"].split()
        self.assertNotIn("commonty-app-git", linux)
        self.assertIn("commonty-app-mail", linux)

    def test_a_changed_unit_runs_with_every_unit_built_from_it(self):
        kw = {"runs": [run(1)], "jobs": {1: {"linux": "success"}}}
        self.assertEqual(self.plan("app", **kw)["linux"], "")
        linux = self.plan("app", since=["core/photos/core/src/lib.rs"], **kw)["linux"].split()
        self.assertIn("commonty-photos-core", linux)
        self.assertIn("commonty-app-photos", linux)
        self.assertNotIn("commonty-mail-core", linux)

    def test_a_system_that_passed_is_not_run_again(self):
        # the names GitHub gives the jobs
        with open(os.path.join(changes.ROOT, ".github/workflows/app.yml")) as f:
            self.assertIn("name: platforms (${{ matrix.os }})", f.read())
        kw = {"runs": [run(1)], "jobs": {1: {"platforms (windows-latest)": "success", "platforms (macos-latest)": "failure"}}}
        self.assertEqual([p["os"] for p in json.loads(self.plan("app", **kw)["platforms"])], ["macos-latest", "macos-15-intel"])
        # how a machine is set up is read by every job
        self.assertEqual(len(json.loads(self.plan("app", since=[".github/apt-install.sh"], **kw)["platforms"])), 3)

    def vm(self, runs, since=("core/git/src/lib.rs",), titles=None, **kw):
        """What is asked for after runs of THEN, each {test: (hash, how its step ended)}: name -> the hashes that passed"""
        def jobs(steps):
            # beside steps that are no test's
            return [{"name": "vm (some)", "conclusion": "failure", "steps": [
                {"name": "What its tests need, built", "conclusion": "success"}, {"name": "", "conclusion": "skipped"},
                *({"name": f"{n} {h * 32}", "conclusion": c} for n, (h, c) in steps.items())]}]
        by_id = {n + 1: jobs(steps) for n, steps in enumerate(runs)}
        with mock.patch.object(changes.Run, "jobs", property(lambda r: by_id[r.id])):
            asked = self.plan("vm", since=since, runs=[run(n, title=(titles or {}).get(n, "")) for n in by_id], **kw)["vm"]
        return {t["name"]: [h[0] for h in t["passed"]] for t in json.loads(asked)}

    def test_a_vm_test_that_passed_is_compared_by_its_machines(self):
        ran = {"git-vm": ("1", "success"), "mail-vm": ("2", "failure"), "games-vm": ("3", "skipped"), "access": ("4", "cancelled")}
        asked = self.vm([ran])
        self.assertEqual([asked[n] for n in ("git-vm", "mail-vm", "games-vm", "access", "unlock")], [["1"], [], [], [], []])
        # how a test runs changed: no pass counts
        self.assertEqual(self.vm([ran], since=[".github/vm-plan.py"])["git-vm"], [])
        self.assertEqual(self.vm([ran], since=None)["git-vm"], [])

    def test_a_vm_test_is_not_asked_for_when_nothing_it_could_read_changed(self):
        ran = {"git-vm": ("1", "success"), "mail-vm": ("2", "failure"), "releases-switch (flat)": ("5", "success")}
        for since in ((), ("docs/design/ci.md",), ("app/music/src/music.rs", "core/git/README.md", ".github/changes.py")):
            asked = self.vm([ran], since=since)
            self.assertNotIn("git-vm", asked, since)
            self.assertNotIn("releases-switch (flat)", asked, since)
            self.assertIn("releases-switch (signed)", asked, since)
            self.assertIn("mail-vm", asked, since)
        for since in (("app/web/screens/git/git.js",), ("Cargo.lock",), ("docs/design/ci.md", "os/base/access/default.nix")):
            self.assertIn("git-vm", self.vm([ran], since=since), since)

    def test_the_newest_result_of_a_vm_test_decides(self):
        good, bad, other = {"git-vm": ("1", "success")}, {"git-vm": ("1", "failure")}, {"git-vm": ("6", "failure")}
        self.assertEqual(self.vm([good, bad])["git-vm"], [])
        self.assertIn("git-vm", self.vm([good, bad], since=()))
        self.assertEqual(self.vm([bad, good])["git-vm"], ["1"])
        # other machines that failed since say nothing of these, but Git alone no longer answers
        self.assertEqual(self.vm([good, other], since=())["git-vm"], ["1"])
        # a run that left it out says nothing
        self.assertNotIn("git-vm", self.vm([good, {}], since=()))

    def test_a_run_of_one_vm_test_by_hand_passes_that_test_alone(self):
        ran = {"git-vm": ("1", "success"), "mail-vm": ("2", "success")}
        asked = self.vm([ran], titles={1: "vm by hand git-vm"})
        self.assertEqual((asked["git-vm"], asked["mail-vm"]), (["1"], []))
        # and nothing of another workflow
        self.assertFalse(changes.Run(run(1, title="vm by hand git-vm"), "app").counts)

    def test_main_s_mac_tests_the_newest_tip(self):
        title = {"title": changes.MAC}
        mac = self.plan("app", only="mac")
        self.assertEqual({k: v for k, v in mac.items() if k != "platforms"},
                         {"mode": "test", "linux": "", "app_build": "false", "walk": "[]", "lint": "", "android": "false"})
        self.assertEqual(json.loads(mac["platforms"]), [{"os": "macos-latest", "units": " ".join(changes.DESKTOP)}])
        # its own pass is the next one's and the complete run's, for that job and no other
        green = {"runs": [run(1, **title)], "jobs": {1: {"platforms (macos-latest)": "success", "linux": "skipped", "platforms-lint": "skipped"}}}
        self.assertEqual(self.plan("app", only="mac", **green)["platforms"], "[]")
        whole = self.plan("app", **green)
        self.assertEqual([p["os"] for p in json.loads(whole["platforms"])], ["windows-latest", "macos-15-intel"])
        self.assertTrue(whole["linux"] and whole["lint"] and whole["walk"] != "[]")
        some = json.loads(self.plan("app", only="mac", since=["core/photos/core/src/lib.rs"], **green)["platforms"])[0]["units"].split()
        self.assertIn("commonty-app-photos", some)
        self.assertNotIn("commonty-app-mail", some)
        # red, or never given a machine: again
        for ended in ("failure", "cancelled"):
            kw = {"runs": [run(1, **title)], "jobs": {1: {"platforms (macos-latest)": ended}}}
            self.assertEqual(len(json.loads(self.plan("app", only="mac", **kw)["platforms"])[0]["units"].split()), len(changes.DESKTOP))

    def test_a_change_starts_a_mac_for_a_mac_s_code_alone(self):
        def changed(f, was, now):
            with mock.patch.object(changes, "git", lambda _, what: was if what.startswith(BASE) else now):
                return changes.mac_change([f], BASE, NOW)
        rs = "app/device/src/device.rs"
        for cfg in ('#[cfg(target_os = "macos")]', '#[cfg(any(target_os = "linux", target_os = "macos"))]', '#[cfg(not(target_os = "macos"))]',
                    '#[cfg(target_vendor = "apple")]', '#[cfg(not(any(windows, target_os = "linux")))]'):
            self.assertTrue(changed(rs, f"{cfg}\nfn f() {{ 1 }}", f"{cfg}\nfn f() {{ 2 }}"), cfg)
            # beside it, not in it
            self.assertFalse(changed(rs, f"{cfg}\nfn f() {{}}\nfn g() {{ 1 }}", f"{cfg}\nfn f() {{}}\nfn g() {{ 2 }}"), cfg)
        for cfg in ("#[cfg(unix)]", "#[cfg(windows)]", '#[cfg(target_os = "linux")]', "", "// as on a macos machine"):
            self.assertFalse(changed(rs, f"{cfg}\nfn f() {{ 1 }}", f"{cfg}\nfn f() {{ 2 }}"), cfg)
        self.assertTrue(changed("app/keystore/src/macos.rs", "fn f() { 1 }", "fn f() { 2 }"))
        toml = '[dependencies]\na = "%s"\n[target.\'cfg(target_os = "macos")\'.dependencies]\nb = "%s"\n'
        self.assertTrue(changed("app/keystore/Cargo.toml", toml % (1, 1), toml % (1, 2)))
        self.assertFalse(changed("app/keystore/Cargo.toml", toml % (1, 1), toml % (2, 1)))
        # no page and no box; the walk, which the Mac's clippy reads
        for f, asks in (("app/web/app.js", False), ("core/ci/executor/src/vm.rs", False), ("app/tauri/src/walk_computers.rs", True)):
            self.assertEqual(changed(f, "", '#[cfg(target_os = "macos")]\nfn f() {}'), asks, f)

    def test_one_system_by_hand(self):
        nothing = {"mode": "test", "linux": "", "app_build": "false", "walk": "[]", "platforms": "[]", "lint": "", "android": "false"}
        passed = {"runs": [run(1)], "jobs": {1: {j: "success" for j in ("linux", "walk", "platforms (windows-latest)", "platforms-lint", "android")}}}
        all_of = self.plan("app")
        for files in (None, ["app/device/src/device.rs"], ["docs/design/app.md"]):
            for ref in (MAIN, "refs/heads/some-branch"):
                for name, own in changes.ONLY.items():
                    got = self.plan("app", files, only=name, ref=ref, **passed)
                    self.assertEqual({k: v for k, v in got.items() if k not in own}, {k: v for k, v in nothing.items() if k not in own}, (name, files))
                    if name != "windows" and files is None:  # whole, though it passed before
                        self.assertEqual({k: got[k] for k in own}, {k: all_of[k] for k in own})
                    if name == "android":
                        self.assertEqual(got["android"], "true")
                    if name == "windows":
                        self.assertEqual([p["os"] for p in json.loads(got["platforms"])], ["windows-latest"])
                        self.assertIn("commonty-app-device", got["lint"].split())
        with self.assertRaises(KeyError):
            self.plan("app", only="macos")

    def test_a_run_with_another_title_passes_nothing(self):
        for title in ("vm by hand, what it costs", "vm by hand git-vm twice", "by hand: vm", "vm once", "vm queue/base main", "app"):
            self.assertEqual(self.vm([{"git-vm": ("1", "success")}], titles={1: title})["git-vm"], [], title)

    def test_the_app_s_jobs_changed_run_again(self):
        for file in (".github/workflows/app.yml", ".github/app-build.sh", ".github/test-run.py"):
            app = self.plan("app", runs=[run(1)], jobs={1: {"linux": "success", "platforms (windows-latest)": "success"}}, since=[file])
            self.assertIn("commonty-app", app["linux"].split(), file)
            self.assertIn("windows-latest", app["platforms"], file)


class Desktops(unittest.TestCase):
    def test_code_for_one_system_is_seen(self):
        for line in ('#[cfg(windows)]', '#[cfg(not(unix))]', 'if cfg!(target_os = "macos") {', '#[cfg(all(test, target_os = "linux"))]',
                     '#[cfg_attr(windows, x)]'):
            self.assertEqual(bool(changes.DESKTOP_CFG.search(line)), "cfg_attr" not in line, line)
        for line in ("use std::os::unix::fs::PermissionsExt;", "unsafe { libc::getuid() }"):
            self.assertTrue(changes.DESKTOP_CFG.search(line), line)
        for line in ("#[cfg(test)]", "let windows = 3;", "#[cfg(feature = \"x\")]"):
            self.assertFalse(changes.DESKTOP_CFG.search(line), line)


class Items(unittest.TestCase):
    def seen(self, was, now):
        with mock.patch.object(changes, "git", lambda _, what: was if what.startswith(BASE) else now):
            return changes.for_one_system("app/x.rs", BASE, NOW)

    def test_only_what_changed_counts(self):
        file = "use a::b;\n\n#[cfg(windows)]\nfn on() {\n    one();\n}\n\n/// both\nfn both() {\n    two();\n}\n"
        self.assertFalse(self.seen(file, file.replace("two", "three")))
        self.assertTrue(self.seen(file, file.replace("one", "three")))
        self.assertTrue(self.seen(file, file.replace("windows", "test")))
        self.assertTrue(self.seen(file, file.replace("    two();", "    #[cfg(unix)]\n    two();")))
        self.assertTrue(self.seen(file, file.replace("#[cfg(windows)]\n", "")))
        self.assertTrue(self.seen("", file))


if __name__ == "__main__":
    unittest.main()
