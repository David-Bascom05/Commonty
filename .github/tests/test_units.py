#!/usr/bin/env python3
# The rules of .github/units.py: a pull request runs the units it touches,
# their dependents only when their promises change, and the walk's sections
# of what it touches. Run: python3 -B .github/tests/test_units.py
import os
import re
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import units  # noqa: E402

# a small workspace: core <- photos-core <- app-photos <- app (the window),
# core <- app-device <- app-photos, app-device <- app-mail <- app
NAMES = {
    "core/storage/core": "commonty-storage-core",
    "core/photos/core": "commonty-photos-core",
    "app/device": "commonty-app-device",
    "app/photos": "commonty-app-photos",
    "app/mail": "commonty-app-mail",
    "app/tauri": "commonty-app",
}
DEPS = {
    "core/storage/core": set(),
    "core/photos/core": {"core/storage/core"},
    "app/device": {"core/storage/core"},
    "app/photos": {"core/photos/core", "app/device"},
    "app/mail": {"app/device"},
    "app/tauri": {"app/photos", "app/mail", "app/device"},
}


def plan(*files):
    return units.plan(list(files), NAMES, DEPS)


class Units(unittest.TestCase):
    def test_an_internal_change_runs_its_unit_alone(self):
        p = plan("core/photos/core/src/lib.rs")
        self.assertEqual(p["units"], ["commonty-photos-core"])
        self.assertFalse(p["walk"])

    def test_an_api_change_runs_every_dependent(self):
        p = plan("core/photos/core/src/lib.rs", "core/photos/core/api.txt")
        self.assertEqual(p["units"], ["commonty-app", "commonty-app-photos", "commonty-photos-core"])
        self.assertEqual(p["promised"], ["commonty-photos-core"])

    def test_a_contract_test_change_runs_every_dependent(self):
        p = plan("core/storage/core/tests/contract.rs")
        self.assertEqual(set(p["units"]), set(NAMES.values()))

    def test_other_tests_are_the_units_own(self):
        p = plan("core/storage/core/tests/ratio.rs")
        self.assertEqual(p["units"], ["commonty-storage-core"])

    def test_a_manifest_or_build_script_is_a_promise(self):
        self.assertIn("commonty-app", plan("app/device/Cargo.toml")["units"])
        self.assertIn("commonty-app", plan("app/mail/build.rs")["units"])

    def test_a_service_walks_its_section_and_the_shell(self):
        p = plan("app/photos/src/photos.rs")
        self.assertEqual(p["units"], ["commonty-app-photos"])
        self.assertEqual(p["sections"], ["shell", "photos"])

    def test_the_device_api_walks_its_dependents_sections_and_the_shell_alone(self):
        p = plan("app/device/api.txt")
        self.assertEqual(p["sections"], ["shell", "mail", "photos", "files", "settings"])

    def test_a_screen_walks_its_section(self):
        p = plan("app/web/screens/git/git.js")
        self.assertEqual(p["units"], [])
        self.assertEqual(p["sections"], ["shell", "git"])
        self.assertEqual(plan("app/web/screens/settings/org.js")["sections"], ["shell", "org"])

    def test_the_pages_start_app_cores_audits_not_its_walk(self):
        names, deps = dict(NAMES, **{"app/core": "commonty-app-core"}), dict(DEPS, **{"app/core": set()})
        p = units.plan(["app/web/kit/tip.js"], names, deps)
        self.assertIn("commonty-app-core", p["units"])
        p = units.plan(["app/web/screens/git/git.js"], names, deps)
        self.assertEqual(p["units"], ["commonty-app-core"])
        self.assertEqual(p["sections"], ["shell", "git"])

    def test_a_unit_started_for_its_audits_counts_what_starts_it(self):
        names, deps = units.graph()
        for path, dirs in units.TESTS_READ.items():
            for d in dirs:
                self.assertIn(path, units.reads(d, deps), (path, d))

    def test_audit_units_are_kept_apart(self):
        names, deps = dict(NAMES, **{"app/core": "commonty-app-core"}), dict(DEPS, **{"app/core": set()})
        p = units.plan(["core/photos/core/src/lib.rs", "app/web/kit/tip.js"], names, deps)
        self.assertEqual(p["audits"], ["commonty-app-core"])
        self.assertEqual(units.plan(["app/core/src/lib.rs", "app/web/kit/tip.js"], names, deps)["audits"], [])

    def test_shared_pages_walk_everything(self):
        p = plan("app/web/app.js")
        self.assertEqual(p["sections"], units.SECTIONS)
        self.assertTrue(p["every_section"])

    def test_a_page_shared_by_some_is_walked_by_all_that_load_it(self):
        for shared in ("app/web/shared/preview", "app/web/shared/photo"):
            for at, _, files in os.walk(os.path.join(units.ROOT, "app/web")):
                for f in files:
                    path = os.path.relpath(os.path.join(at, f), units.ROOT)
                    # the start page loads every service's styles
                    if not f.endswith((".js", ".html", ".css")) or path.startswith(shared) or f == "index.html":
                        continue
                    with open(os.path.join(at, f), errors="replace") as t:
                        if shared.removeprefix("app/web/") + "/" in t.read():
                            self.assertLessEqual(set(plan(path)["sections"]), set(plan(shared + "/x.js")["sections"]), path)

    def test_every_service_has_its_screens(self):
        own = {s for v in units.SCREENS.values() for s in v}
        self.assertEqual(own, set(units.SECTIONS))

    def test_the_windows_own_code_walks_everything(self):
        self.assertEqual(plan("app/tauri/src/commands.rs")["sections"], units.SECTIONS)

    def test_a_walk_fixture_walks_its_section(self):
        self.assertEqual(plan("app/tauri/src/walk_movies.rs")["sections"], ["shell", "movies"])
        self.assertEqual(plan("app/tauri/src/walk.rs")["sections"], units.SECTIONS)

    def test_files_read_from_outside_touch_their_readers(self):
        self.assertEqual(plan("workers/mail/index.js")["units"], ["commonty-app-mail"])
        self.assertIn("commonty-app-device", plan("fleet/fleet.json")["units"])

    def test_notes_run_nothing(self):
        p = plan("docs/design/ci.md", "app/photos/NOTES.md")
        self.assertEqual(p["units"], [])
        self.assertFalse(p["walk"])

    def test_the_workspace_or_ci_runs_everything(self):
        for f in ("Cargo.lock", "Cargo.toml", ".github/workflows/app.yml"):
            p = plan(f)
            self.assertTrue(p["all"], f)
            self.assertEqual(set(p["units"]), set(NAMES.values()))
            self.assertEqual(p["sections"], units.SECTIONS)

    def test_an_unknown_range_runs_everything(self):
        self.assertTrue(units.plan(None, NAMES, DEPS)["all"])

    def test_the_real_graph_holds_every_member_and_its_paths(self):
        names, deps = units.graph()
        self.assertIn("app/tauri", deps)
        self.assertIn("app/device", deps["app/photos"])
        for d, ds in deps.items():
            self.assertNotIn(d, ds)
            self.assertTrue(ds <= set(deps), d)

    def test_every_app_crate_is_walked(self):
        names, deps = units.graph()
        for d, n in names.items():
            if d.startswith("app/") and d not in ("app/keystore", "app/authn", "app/agent"):
                self.assertIn(n, units.WALKED, n)

    def test_the_sections_are_the_walks(self):
        with open(os.path.join(units.ROOT, "app/tauri/src/walk.rs")) as f:
            walk = f.read()
        line = next(x for x in walk.splitlines() if x.startswith("pub const SECTIONS"))
        self.assertEqual(line, "pub const SECTIONS: &[&str] = &[" + ", ".join(f'"{s}"' for s in units.SECTIONS) + "];")



class Shards(unittest.TestCase):
    def test_the_linux_tests_are_on_two_machines_where_they_are_many(self):
        where = {n: d for d, n in units.graph()[0].items()}
        two = units.halves(list(where), where)
        self.assertEqual(sorted(two[0] + two[1]), sorted(where))
        takes = [sum(units.seconds(n, where[n], set(where.values())) for n in m) for m in two]
        self.assertLess(abs(takes[0] - takes[1]), 15, takes)
        self.assertEqual(units.halves(["commonty-app-mail"], where), [["commonty-app-mail"]])
        self.assertEqual(units.halves([], where), [])
        self.assertLessEqual(set(units.TESTS), set(where), "a crate that is no more")

    def test_every_section_is_walked_once_beside_what_it_starts_from(self):
        for asked in (units.SECTIONS, ["shell", "org", "settings"], ["shell", "mail"], ["shell"]):
            got = units.shards(asked)
            walked = [s for m in got for s in m["sections"].split(",")]
            self.assertEqual(sorted(walked), sorted(s for s in asked if s != "shell") or ["shell"])
            self.assertLessEqual(len(got), units.SHARDS)
            self.assertEqual([m["agent"] for m in got], [True] + [False] * (len(got) - 1))
            for m in got:
                if "org" in m["sections"].split(","):
                    self.assertIn("settings", m["sections"].split(",")) if "settings" in asked else None
        self.assertEqual(units.shards([]), [])
        self.assertEqual(set(units.SECONDS), set(units.SECTIONS) - {"shell"})

    def test_no_machine_comes_near_the_walks_time_limit(self):
        with open(os.path.join(units.ROOT, "app/check-native-ui.sh"), encoding="utf-8") as f:
            limit = int(re.search(r"run_case walk (\d+) ", f.read())[1])
        for m in units.shards(units.SECTIONS):
            took = sum(units.SECONDS[s] for s in m["sections"].split(","))
            # the shell is walked too, about 90 s; a quarter of the limit stays free for a slow machine
            self.assertLessEqual(took + 90, limit * 3 / 4, m["sections"])


class Lint(unittest.TestCase):
    def test_the_two_macs_share_their_code(self):
        # app.yml lints the Apple-silicon Mac's alone: code for one Mac's
        # processor in a crate the Macs test would go unlinted
        root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        for top in ("app", "core/loopback"):
            for d, dirs, files in os.walk(os.path.join(root, top)):
                dirs[:] = [x for x in dirs if x != "target"]
                for n in files:
                    if n.endswith((".rs", "Cargo.toml")):
                        with open(os.path.join(d, n), errors="replace") as f:
                            self.assertNotRegex(f.read(), r'target_arch\s*=\s*"(x86_64|aarch64)"',
                                                f"{os.path.join(d, n)}: lint macos-15-intel too (app.yml)")


if __name__ == "__main__":
    unittest.main()
