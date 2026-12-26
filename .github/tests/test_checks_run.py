#!/usr/bin/env python3
"""No check and no test file without a workflow that runs it: a new one fails
here until a workflow names it, or it is listed below with why not.
Run: python3 -m unittest discover -s .github/tests -p 'test_*.py'"""
import glob
import json
import os
import pathlib
import re
import subprocess
import tomllib
import sys
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import changes  # noqa: E402
import nixchecks  # noqa: E402
import units  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
WORKFLOWS = ROOT / ".github/workflows"

# a check another job stands for: (the workflow, what it runs there)
ELSEWHERE = {
    "android-clippy": ("app.yml", "cargo clippy --no-deps --target aarch64-linux-android"),
    "ci-engine": ("os.yml", "bash tests/ci/plan-repository.sh"),
    "boxes": ("os.yml", "nix eval --json .#nixosConfigurations"),
    "proofs-current": ("proofs.yml", "\n  current:\n"),
    "storage": ("storage.yml", "-p commonty-storage -p"),
    "storage-with-protection": ("storage.yml", "--features commonty-storage/home-loss-protection"),
    "transport": ("storage.yml", "-p commonty-transport"),
    "app": ("app.yml", "./check-native-ui.sh"),
    "app-mail-frame": ("app.yml", "./check-native-ui.sh"),
}

# the same crates' `cargo test`, as app.yml's linux job runs it
BY_CARGO = {"accounts", "app-audit", "ci", "cli", "compute", "control", "feed", "games", "git", "mail", "monty-all", "monty-api",
            "monty-docs", "monty-eval", "monty-w8", "monty-w9", "movies", "music", "network", "pages", "pages-monty", "photos",
            "projects-monty", "provenance", "updates"}

# checks no workflow runs, and why. A VM test or a name a workflow builds needs
# no entry
ALLOWED = {
    "storage-speed": "timings: a shared hosted runner is no measure of them",
    "android-vm": "the phone walk under an emulator (KVM): not yet tried on a hosted runner",
    "android-apk": "the release's build, not a test; app.yml lints the same code for Android",
    "android-phone-apk": "a build to try on a real phone by hand",
    "ci-image-android": "a 40 GB runner image, built by the box that offers it",
    "ci-image-commonty": "a runner image the box builds; ci-vm-commonty boots its configuration",
    "ci-image-ubuntu-slim": "a runner image the box builds; ci-vm-ubuntu boots its configuration",
    "ci-image-replay": "records and replays GitHub's image with the network: run when the lock changes",
    "ci-windows-guest": "a part of the Windows image, which needs Microsoft's media",
    "ci-windows-builder": "what a box runs to build its Windows image (os/services/ci)",
    "ci-windows-scan": "the Windows image's key search, run by the box's builder",
    "ci-windows-lean-record": "a recorder, run by hand with the network",
    "ci-windows-lean-builder": "what a box runs to build its lean Windows image",
    "ci-windows-full-record": "a recorder, run by hand with the network",
    "ci-windows-one-level": "a script run on the laptop on a VM test's kept disks",
    "compute-image-games": "a computer's image, built by the box that hosts it",
}

# built as part of the VM tests that boot them (their very derivation)
BUILT_BY_VM_TESTS = {"ci-image-nixos", "ci-image-ubuntu-full", "compute-image-nixos"}

# every other test file, and the line that runs it: (file with the line, line)
FILES = {
    "workers/*/*.test.mjs": ("tests/default.nix", None),  # in a `node --test` line
    ".github/tests/test_*.py": (".github/workflows/os.yml", "for d in tests release runner storage"),
    ".github/release/test_*.py": (".github/workflows/os.yml", "for d in tests release runner storage"),
    ".github/storage/test_*.py": (".github/workflows/os.yml", "for d in tests release runner storage"),
    ".github/runner/test_*.py": (".github/workflows/os.yml", "for d in tests release runner storage"),
    "proofs/code/test_*.py": (".github/workflows/proofs.yml", "-p 'test_check_source.py'"),
    # the window's Monty tests: the monty-ui and monty-w9-ui checks copy and run them
    # the guides against the screens: run by a test in .github/tests
    "tests/web/guide.test.mjs": (".github/tests/test_guide.py", "tests/web/guide.test.mjs"),
    "app/web/kit/monty.test.mjs": ("tests/default.nix", "${../app/web/kit/monty.test.mjs}"),
    "app/web/kit/within.test.mjs": ("tests/default.nix", "${../app/web/kit/within.test.mjs}"),
    "app/web/kit/strength.test.mjs": ("tests/default.nix", "${../app/web/kit/strength.test.mjs}"),
    "app/web/kit/sidenav.test.mjs": ("tests/default.nix", "${../app/web/kit/sidenav.test.mjs}"),
    "app/web/screens/passwords/views.test.mjs": ("tests/default.nix", "${../app/web/screens/passwords/views.test.mjs}"),
    "app/web/monty/model.test.mjs": ("tests/default.nix", "${../app/web/monty/model.test.mjs}"),
    "app/web/screens/git/trail.test.mjs": ("tests/default.nix", "${../app/web/screens/git/trail.test.mjs}"),
    "app/web/monty/place.test.mjs": ("tests/default.nix", "${../app/web/monty/place.test.mjs}"),
    "app/web/screens/monty-w9.test.mjs": ("tests/default.nix", "${../app/web/screens/monty-w9.test.mjs}"),
    "app/web/screens/photos/mapstyle.test.mjs": ("tests/default.nix", "${../app/web/screens/photos/mapstyle.test.mjs}"),
    "app/web/screens/pages/cell.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/cell.test.mjs}"),
    "app/web/screens/pages/grid.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/grid.test.mjs}"),
    "app/web/screens/pages/edits.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/edits.test.mjs}"),
    "app/web/screens/pages/fields.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/fields.test.mjs}"),
    "app/web/screens/pages/filter.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/filter.test.mjs}"),
    "app/web/screens/pages/layout.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/layout.test.mjs}"),
    "app/web/screens/pages/history.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/history.test.mjs}"),
    "app/web/screens/pages/files.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/files.test.mjs}"),
    "app/web/shared/emoji/search.test.mjs": ("tests/default.nix", "${../app/web/shared/emoji/search.test.mjs}"),
    "app/web/screens/pages/preview.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/preview.test.mjs}"),
    "app/web/screens/pages/people.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/people.test.mjs}"),
    "app/web/screens/pages/links.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/links.test.mjs}"),
    "app/web/screens/photos/added.test.mjs": ("tests/default.nix", "${../app/web/screens/photos/added.test.mjs}"),
    "app/web/screens/photos/glances.test.mjs": ("tests/default.nix", "${../app/web/screens/photos/glances.test.mjs}"),
    "app/web/reminders.test.mjs": ("tests/default.nix", " web/reminders.test.mjs"),
    "app/web/shared/editor/adds.test.mjs": ("tests/default.nix", " web/shared/editor/adds.test.mjs"),
    "app/web/shared/editor/dates.test.mjs": ("tests/default.nix", " web/shared/editor/dates.test.mjs"),
    "app/web/shared/editor/kinds.test.mjs": ("tests/default.nix", " web/shared/editor/kinds.test.mjs"),
    "app/web/shared/editor/lines.test.mjs": ("tests/default.nix", " web/shared/editor/lines.test.mjs"),
    "app/web/shared/editor/marks.test.mjs": ("tests/default.nix", " web/shared/editor/marks.test.mjs"),
    "app/web/shared/editor/nest.test.mjs": ("tests/default.nix", " web/shared/editor/nest.test.mjs"),
    "app/web/shared/editor/table.test.mjs": ("tests/default.nix", " web/shared/editor/table.test.mjs"),
    "app/web/shared/editor/take.test.mjs": ("tests/default.nix", " web/shared/editor/take.test.mjs"),
    "app/web/shared/editor/undo.test.mjs": ("tests/default.nix", " web/shared/editor/undo.test.mjs"),
    "app/web/shared/photo/look.test.mjs": ("tests/default.nix", "${../app/web/shared/photo/look.test.mjs}"),
    "app/web/screens/passwords/draft.test.mjs": ("tests/default.nix", "${../app/web/screens/passwords/draft.test.mjs}"),
    "app/web/screens/passwords/codes.test.mjs": ("tests/default.nix", "${../app/web/screens/passwords/codes.test.mjs}"),
    "app/web/screens/photos/steps.test.mjs": ("tests/default.nix", "${../app/web/screens/photos/steps.test.mjs}"),
    "app/web/screens/photos/facts.test.mjs": ("tests/default.nix", "${../app/web/screens/photos/facts.test.mjs}"),
    "app/web/screens/photos/edit.test.mjs": ("tests/default.nix", "${../app/web/screens/photos/edit.test.mjs}"),
    "app/web/screens/photos/marks.test.mjs": ("tests/default.nix", "${../app/web/screens/photos/marks.test.mjs}"),
    "app/web/kit/colours.test.mjs": ("tests/default.nix", "${../app/web/kit/colours.test.mjs}"),
    "app/web/screens/photos/crop.test.mjs": ("tests/default.nix", "${../app/web/screens/photos/crop.test.mjs}"),
    "app/web/screens/photos/frame.test.mjs": ("tests/default.nix", "${../app/web/screens/photos/frame.test.mjs}"),
    "app/web/screens/settings/box-meta.test.mjs": ("tests/default.nix", "${../app/web/screens/settings/box-meta.test.mjs}"),
    "app/web/screens/settings/about-text.test.mjs": ("tests/default.nix", "${../app/web/screens/settings/about-text.test.mjs}"),
    "tests/movies/player.test.mjs": (".github/tests/test_web.py", "tests/movies/player.test.mjs"),
    "tests/web/example_screen.test.mjs": (".github/tests/test_web.py", "tests/web/example_screen.test.mjs"),
    "tests/web/photos_editor.test.mjs": (".github/tests/test_web.py", "tests/web/photos_editor.test.mjs"),
    "tests/web/photos_filters.test.mjs": (".github/tests/test_web.py", "tests/web/photos_filters.test.mjs"),
    "tests/web/photos_markup.test.mjs": (".github/tests/test_web.py", "tests/web/photos_markup.test.mjs"),
    "tests/web/photos_map.test.mjs": (".github/tests/test_web.py", "tests/web/photos_map.test.mjs"),
    "tests/web/app.test.mjs": (".github/tests/test_web.py", "tests/web/app.test.mjs"),
    "tests/web/preview.test.mjs": (".github/tests/test_web.py", "tests/web/preview.test.mjs"),
    "tests/web/pictures.test.mjs": (".github/tests/test_web.py", "tests/web/pictures.test.mjs"),
    "tests/web/kicad.test.mjs": (".github/tests/test_web.py", "tests/web/kicad.test.mjs"),
    "tests/web/drawings.test.mjs": (".github/tests/test_web.py", "tests/web/drawings.test.mjs"),
    "tests/web/robots.test.mjs": (".github/tests/test_web.py", "tests/web/robots.test.mjs"),
    "tests/web/objs.test.mjs": (".github/tests/test_web.py", "tests/web/objs.test.mjs"),
    "tests/web/shapes.test.mjs": (".github/tests/test_web.py", "tests/web/shapes.test.mjs"),
    "tests/web/music.test.mjs": (".github/tests/test_web.py", "tests/web/music.test.mjs"),
    "tests/web/computers.test.mjs": (".github/tests/test_web.py", "tests/web/computers.test.mjs"),
    "tests/extension/find.test.mjs": (".github/tests/test_web.py", "tests/extension/find.test.mjs"),
    "tests/web/movies.test.mjs": (".github/tests/test_web.py", "tests/web/movies.test.mjs"),
    "tests/web/git_runs.test.mjs": (".github/tests/test_web.py", "tests/web/git_runs.test.mjs"),
    "tests/web/projects_filters.test.mjs": (".github/tests/test_web.py", "tests/web/projects_filters.test.mjs"),
    "tests/web/projects_finder.test.mjs": (".github/tests/test_web.py", "tests/web/projects_finder.test.mjs"),
    "tests/web/projects_written.test.mjs": (".github/tests/test_web.py", "tests/web/projects_written.test.mjs"),
    "tests/web/projects_order.test.mjs": (".github/tests/test_web.py", "tests/web/projects_order.test.mjs"),
    "tests/web/terminal.test.mjs": (".github/tests/test_web.py", "tests/web/terminal.test.mjs"),
    "tests/web/terminal_view.test.mjs": (".github/tests/test_web.py", "tests/web/terminal_view.test.mjs"),
    "tests/web/markdown.test.mjs": (".github/tests/test_web.py", "tests/web/markdown.test.mjs"),
    "tests/kit/*.test.mjs": (".github/tests/test_web.py", '(ROOT / "tests/kit").glob("*.test.mjs")'),
    "tests/alerts/boxes-list.sh": ("tests/default.nix", "${./alerts/boxes-list.sh}"),
    "tests/alerts/power.sh": ("tests/default.nix", "${./alerts/power.sh}"),
    "tests/ci/queue.sh": ("tests/default.nix", "${./ci/queue.sh}"),
    "tests/ci/plan-repository.sh": (".github/workflows/os.yml", "bash tests/ci/plan-repository.sh"),
    "tests/prebuilt.sh": None,  # used by nothing any more, to be deleted
    "tests/no-addresses.sh": ("tests/default.nix", "${./no-addresses.sh}"),
    "tests/firmware.sh": ("tests/default.nix", "${./firmware.sh}"),
    "tests/git/site-test.sh": ("tests/default.nix", "${./git/site-test.sh}"),
    "tests/photos/video-test.sh": ("tests/default.nix", "${./photos/video-test.sh}"),
    "tests/ui/crawl-test.sh": ("tests/default.nix", "${./ui/crawl-test.sh}"),
    "tests/kit/icon-lines.sh": ("tests/default.nix", "${./kit/icon-lines.sh}"),
    "tests/kit/picker.sh": ("tests/default.nix", "${./kit/picker.sh}"),
    "tests/errors/errors.sh": ("tests/default.nix", "${./errors/errors.sh}"),
    "tests/web/lists-test.sh": ("tests/default.nix", "${./web/lists-test.sh}"),
    # helpers and scripts a person runs, not tests of their own
    "tests/photos/samples.sh": (".github/workflows/package.yml", "bash tests/photos/samples.sh"),
    "tests/movies/walk-film.sh": ("app/check-native-ui.sh", "tests/movies/walk-film.sh"),
    "tests/fixtures/test-library/make.sh": None,  # makes a fixture
    "tests/android/signin.sh": None,  # sourced by walk.sh
    "tests/android/after.sh": None,  # sourced by walk.sh
    "tests/android/walk.sh": None,  # the android-vm check, above
    "tests/ci/windows-one-level.sh": None,  # the ci-windows-one-level check, above
    "tests/ci/ubuntu-full-workflows.sh": None,  # by hand: a booted image and the network
    "tests/monty/run-matrix.sh": None,  # the model survey on the laptop: GGUFs and a GPU (tests/monty/README.md)
    "tests/monty/tuning/*.sh": None,  # a tuned adapter's acceptance on the laptop (tests/monty/tuning)
    "tests/test-account/live.sh": None,  # the nightly install on the laptop (app/nightly)
    # the box's programs as the updater's simulator stands in for them
    "tests/updates/sim/fake.sh": (".github/workflows/app.yml", "tests/updates/sim/sim.py"),
    "tests/disks/sim/fake.sh": (".github/workflows/os.yml", "tests/disks/sim/sim.py"),
}

# scripts under tests/ that nothing runs, and why not: everything else under
# tests/ that is Python or JavaScript is read by a check (a VM test's
# <area>/<name>.py, a helper a .nix or .sh names), as Scripts holds
UNUSED = {
    # makes the recordings that tests/web/terminal.test.mjs reads
    "tests/web/terminal/record.py": "by hand, as root: runs vim, htop and tmux",
    # a debugging run of the Windows guest that ends by raising; no check
    # names it
    "tests/ci/ci-vm-windows-debug.py": "a debugging script, not a test",
    # the unlock service's first stand-in; the VM tests run the real Worker
    # (tests/disks/worker.nix) and nothing has read this since
    "tests/unlock/worker.py": "superseded by workers/unlock/worker.js",
    # a tuned adapter's making, on the laptop with a GPU and a teacher model
    # (tests/monty/tuning/README.md)
    "tests/monty/tuning/distill_label.py": "by hand: a GPU and a teacher model",
    "tests/monty/tuning/train_lora.py": "by hand: a GPU",
}

TEST = re.compile(r"#\[(tokio::)?test\b|proptest!")


def text(path):
    return (ROOT / path).read_text()


def workflows():
    return "\n".join(p.read_text() for p in sorted(WORKFLOWS.glob("*.yml")))


def checks():
    """name -> whether it is a NixOS test, as vm.yml's plan reads them"""
    vm = changes.tests()
    body = text("tests/default.nix")
    body = body[body.index("\nin\n{\n"):]
    return {n: n in vm for n in {*re.findall(r"(?m)^  ([a-z0-9-]+) =", body), *vm}}


def named():
    return set(re.findall(r"checks\.x86_64-linux\.([a-z0-9-]+)", workflows())) | set(nixchecks.CHECKS)


def crates():
    """crate name -> (folder, has tests)"""
    out = {}
    for d in tomllib.loads(text("Cargo.toml"))["workspace"]["members"]:
        name = tomllib.loads(text(f"{d}/Cargo.toml"))["package"]["name"]
        files = glob.glob(f"{ROOT}/{d}/src/**/*.rs", recursive=True) + glob.glob(f"{ROOT}/{d}/tests/**/*.rs", recursive=True)
        out[name] = (d, any(TEST.search(pathlib.Path(f).read_text()) for f in files))
    return out


class Checks(unittest.TestCase):
    def test_every_check_is_run_or_listed(self):
        ran = named()
        missing = sorted(n for n, vm in checks().items()
                         if not vm and n not in ran and n not in ELSEWHERE and n not in ALLOWED
                         # built by the VM tests that boot them
                         and n not in BUILT_BY_VM_TESTS and n not in BY_CARGO)
        self.assertEqual(missing, [], "add each to a workflow (nixchecks.py), or say why not")

    def test_the_lists_hold_only_what_is_there(self):
        names, ran = checks(), named()
        for n in [*ELSEWHERE, *ALLOWED, *BUILT_BY_VM_TESTS, *BY_CARGO]:
            self.assertIn(n, names, n)
        for n in ALLOWED:
            self.assertNotIn(n, ran, f"{n} is run now: take it off the list")
        for n, (workflow, line) in ELSEWHERE.items():
            self.assertIn(line, (WORKFLOWS / workflow).read_text(), n)
        for n in ran:
            self.assertIn(n, names, f"a workflow names {n}, which is no check")

    # 4 GB and a minute: never beside other work on somebody's own machine
    @unittest.skipUnless(os.environ.get("VM_PLAN_NEEDS_NIX"), "evaluates every check: os.yml's checks job does")
    def test_the_names_read_are_the_flake_s(self):
        # a NixOS test has a driver: vm.yml runs exactly these
        done = subprocess.run(
            ["nix", "eval", "--json", "--no-write-lock-file", f"git+file://{ROOT}?shallow=1#checks.x86_64-linux",
             "--apply", "builtins.mapAttrs (_: c: c ? driverInteractive)"], capture_output=True, text=True)
        # what nix said, when it failed: its exit status alone told nobody why
        self.assertEqual(done.returncode, 0, f"nix eval ended with {done.returncode}:\n{done.stderr[-6000:]}")
        self.assertEqual({n: bool(vm) for n, vm in checks().items()}, json.loads(done.stdout))


class Files(unittest.TestCase):
    def test_every_test_file_is_run(self):
        found = set()
        for pattern in ("**/*.test.mjs", "**/test_*.py", "**/*_test.py", "tests/**/*.sh", ".github/**/test_*.py"):
            found |= {os.path.relpath(f, ROOT) for f in glob.glob(f"{ROOT}/{pattern}", recursive=True)}
        found = {f for f in found if not {"node_modules", "target"} & set(f.split("/"))}
        for f in sorted(found):
            rule = [p for p in FILES if pathlib.PurePath(f).match(p)]
            self.assertTrue(rule, f"nothing runs {f}: add the job, and it here")
            if FILES[rule[0]] is None:
                continue
            where, line = FILES[rule[0]]
            if line is None:
                folder_file = "/".join(f.split("/")[-2:])
                run = " ".join(l for l in text(where).splitlines() if "node --test" in l)
                self.assertIn(folder_file, run, f)
            else:
                self.assertIn(line, text(where), f)

    def test_every_script_under_tests_is_read_by_a_check(self):
        default = text("tests/default.nix")
        # a VM test is vm "<area>" "<name>" (its script <area>/<name>.py, or another's: script = "<name>")
        pairs = set(re.findall(r'"([a-z0-9-]+)"\s+"([a-z0-9-]+)"', default))
        scripts = set(re.findall(r'script\s*=\s*"([a-z0-9-]+)"', default))
        readers = {f: (ROOT / f).read_text(errors="replace") for f in subprocess.run(
            ["git", "-C", str(ROOT), "ls-files", "tests", ".github", "app/check-native-ui.sh"],
            capture_output=True, text=True, check=True).stdout.split()
            if f.endswith((".nix", ".sh", ".py", ".yml")) and f != ".github/tests/test_checks_run.py"}
        left = []
        for path in sorted(glob.glob(f"{ROOT}/tests/**/*.py", recursive=True) + glob.glob(f"{ROOT}/tests/**/*.js", recursive=True)):
            f = os.path.relpath(path, ROOT)
            parts = f.split("/")
            if {"node_modules", "target"} & set(parts):
                continue
            stem = parts[-1].rsplit(".", 1)[0]
            used = (len(parts) == 3 and ((parts[1], stem) in pairs or stem in scripts)) or any(
                parts[-1] in t and g != f for g, t in readers.items())
            if f in UNUSED:
                self.assertFalse(used, f"{f} is read by a check now: take it off UNUSED")
            elif not used:
                left.append(f)
        self.assertEqual(left, [], "nothing reads these: a check, or UNUSED with why not")

    def test_every_crate_s_tests_are_run(self):
        ran = set(re.findall(r"-p (commonty[a-z-]*)", workflows()))
        # a complete run's plan (changes.py): app.yml's linux job, and storage's
        with mock.patch.object(changes.History, "runs", []):
            ran |= set(changes.plan("app", "", "HEAD")["linux"].split()) | set(changes.STORAGE)
        missing = sorted(n for n, (_, tests) in crates().items() if tests and n not in ran)
        self.assertEqual(missing, [], "no workflow runs these crates' tests")


if __name__ == "__main__":
    unittest.main()
