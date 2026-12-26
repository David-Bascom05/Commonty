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
    def plan(self, workflow, files=None, runs=(), jobs=None, since=(), before=None, ref=MAIN, event="workflow_dispatch"):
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
            return changes.plan(workflow, base, NOW, event, QUEUE if base and ref == MAIN and event == "workflow_dispatch" else ref)


class Desktop(unittest.TestCase):
    def test_a_core_change_for_windows_with_a_page_change_tests_every_desktop_unit(self):
        # app/core runs for its page audits only: it does not stand in for the
        # desktop units the Windows-only core change reaches
        plan = units.plan(["core/storage/store/src/lib.rs", "app/web/kit/tip.js"], changes.NAMES, changes.DEPS)
        self.assertIn("commonty-app-core", plan["audits"])
        self.assertEqual(sorted(changes.desktop_units(plan)), sorted(changes.DESKTOP))
        with mock.patch.object(changes, "git", lambda *a: "#[cfg(windows)]\nfn f() {}"):
            self.assertTrue(changes.platform_change(["core/storage/store/src/lib.rs", "app/web/kit/tip.js"], BASE, NOW))

    def test_a_desktop_change_with_a_page_change_tests_that_unit_and_the_audits(self):
        plan = units.plan(["app/photos/src/photos.rs", "app/web/kit/tip.js"], changes.NAMES, changes.DEPS)
        self.assertEqual(sorted(changes.desktop_units(plan)), ["commonty-app-core", "commonty-app-photos"])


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
        self.assertEqual(asked[0], "storage-mixed")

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
                return changes.shared(BASE, NOW)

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
            self.assertIsNone(changes.shared(BASE, NOW))
        with mock.patch.object(changes, "shared", lambda *a: set()):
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
        self.assertEqual(asked("timeout = 1", "timeout = 2"), ["storage-mixed"] * 3)  # a job a part
        self.assertEqual(asked("  git-vm =", '  mail-vm = vm "mail" "mail-vm" { };\n  git-vm ='), ["mail-vm"])
        self.assertGreater(len(asked("shared = 1", "shared = 2")), 40)

    def test_a_queued_change_is_compared_with_what_it_changes(self):
        asked = json.loads(self.plan("vm", ["core/git/src/lib.rs"])["vm"])
        self.assertEqual([t["same"] for t in asked], [[BASE]] * len(asked))
        # not where how a test runs changed
        self.assertEqual(json.loads(self.plan("vm", [".github/vm-plan.py"])["vm"])[0]["same"], [])

    def test_a_test_in_parts_is_a_job_a_part(self):
        text = open(os.path.join(changes.ROOT, "tests/updates/releases-switch.py")).read()
        parts = re.findall(r'"([\w-]+)": ', text[text.index("run_parts({"):])
        got = changes.jobs_of([{"check": "releases-switch", "same": []}, {"check": "git-vm", "same": [BASE]}], changes.tests())
        self.assertEqual(got, [{"check": "releases-switch", "same": [], "part": p} for p in parts] + [{"check": "git-vm", "same": [BASE], "part": ""}])

    def test_a_part_is_found_where_the_file_leaves_the_folder_s_name_out(self):
        parts = re.findall(r'"([\w-]+)": \w+[,}]', re.search(r"(?m)^parts = \{.*", open(os.path.join(changes.ROOT, "tests/storage/mixed.py")).read())[0])
        self.assertEqual(len(parts), 3)
        self.assertEqual([j["part"] for j in changes.jobs_of([{"check": "storage-mixed", "same": []}], changes.tests())], parts)

    def test_every_area_is_a_folder_of_tests(self):
        for path, areas in changes.AREAS.items():
            self.assertTrue(os.path.exists(os.path.join(changes.ROOT, path)), path)
            self.assertLessEqual(set(areas), set(changes.tests().values()), path)
        self.assertLessEqual(set(changes.LONG + changes.NEXT), set(changes.tests()))

    def test_main_builds_caches_and_tests_nothing(self):
        for kw in ({"event": "push"}, {"event": "schedule"}):
            app = self.plan("app", **kw)
            self.assertEqual((app["mode"], app["walk"], app["lint"]), ("cache", "[]", ""))
        self.assertNotIn("macos", self.plan("app", event="push")["platforms"])
        self.assertIn("macos-15-intel", self.plan("app", event="schedule")["platforms"])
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

    def test_a_vm_test_that_passed_is_compared_there(self):
        kw = {"runs": [run(1)], "jobs": {1: {"vm (git-vm)": "success", "vm (mail-vm)": "failure"}}}
        bases = {t["check"]: t["same"] for t in json.loads(self.plan("vm", since=["core/git/src/lib.rs"], **kw)["vm"])}
        self.assertEqual((bases["git-vm"], bases["mail-vm"], bases["games-vm"]), ([THEN], [], []))
        bases = {t["check"]: t["same"] for t in json.loads(self.plan("vm", since=["docs/design/ci.md"], **kw)["vm"])}
        self.assertNotIn("git-vm", bases)
        self.assertIn("mail-vm", bases)
        bases = {t["check"]: t["same"] for t in json.loads(self.plan("vm", since=[".github/vm-plan.py"], **kw)["vm"])}
        self.assertEqual(bases["git-vm"], [])

    def test_a_vm_test_left_out_for_its_machines_did_not_pass(self):
        for ran, base in (("success", [THEN]), ("skipped", [])):
            with mock.patch.object(changes.Run, "jobs", [{"name": "vm (git-vm)", "conclusion": "success", "steps": [{"name": "The test", "conclusion": ran}]}]):
                bases = {t["check"]: t["same"] for t in json.loads(self.plan("vm", since=["core/git/src/lib.rs"], runs=[run(1)])["vm"])}
            self.assertEqual(bases["git-vm"], base, ran)
        with open(os.path.join(changes.ROOT, ".github/workflows/vm.yml")) as f:
            self.assertIn("- name: The test\n        if: steps.make.outputs.run\n", f.read())

    def test_a_part_that_failed_before_its_test_is_a_failure(self):
        """red though another part is green: broken as it was built is no test left out"""
        def job(part, ended, ran):
            return {"name": f"vm (git-vm) ({part})", "conclusion": ended, "steps": [{"name": "The test", "conclusion": ran}]}
        for ended, ran, said in (("failure", "skipped", False), ("timed_out", "skipped", False), ("cancelled", "skipped", None),
                                 ("success", "skipped", None), ("success", "success", True)):
            r = changes.Run(run(1), "vm")
            r.jobs = [job("a", "success", "success"), job("b", ended, ran)]
            self.assertIs(r.said("vm (git-vm)"), said, (ended, ran))

    def test_a_test_in_parts_passed_only_if_each_did(self):
        for last, base in (("success", [THEN]), ("failure", [])):
            kw = {"runs": [run(1)], "jobs": {1: {"vm (git-vm) (a)": "success", "vm (git-vm) (b)": last}}}
            bases = {t["check"]: t["same"] for t in json.loads(self.plan("vm", since=["core/git/src/lib.rs"], **kw)["vm"])}
            self.assertEqual(bases.get("git-vm"), base, last)

    def test_a_run_by_hand_passes_nothing(self):
        for title in ("vm by hand git-vm", "vm by hand, what it costs", "by hand: vm", "vm once", "vm queue/base main", "app"):
            kw = {"runs": [run(1, title=title)], "jobs": {1: {"vm (git-vm)": "success"}}}
            bases = {t["check"]: t["same"] for t in json.loads(self.plan("vm", **kw)["vm"])}
            self.assertEqual(bases.get("git-vm"), [], title)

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
        for line in ("#[cfg(test)]", "let windows = 3;", "#[cfg(feature = \"x\")]"):
            self.assertFalse(changes.DESKTOP_CFG.search(line), line)


if __name__ == "__main__":
    unittest.main()
