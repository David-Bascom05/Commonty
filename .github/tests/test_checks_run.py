#!/usr/bin/env python3
"""No check and no test file without a workflow that runs it: a new one fails
here until a workflow names it, or it is listed below with why not.
Run: python3 -m unittest discover -s .github/tests -p 'test_*.py'"""
import glob
import importlib.util
import json
import os
import pathlib
import re
import shutil
import subprocess
import tomllib
import sys
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import units  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
WORKFLOWS = ROOT / ".github/workflows"

# a check another job stands for: (the workflow, what it runs there)
ELSEWHERE = {
    "android-clippy": ("app.yml", "cargo clippy --no-deps --target aarch64-linux-android"),
    "boxes": ("os.yml", "nix eval --json .#nixosConfigurations"),
        "proofs-current": ("proofs.yml", "\n  current:\n"),
    "storage": ("storage.yml", "-p commonty-storage -p"),
    "storage-with-protection": ("storage.yml", "--features commonty-storage/home-loss-protection"),
    "transport": ("storage.yml", "-p commonty-transport"),
    "app": ("app.yml", "./check-native-ui.sh"),  # and app-audit, app-mail-frame in os.yml
}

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
    ".github/tests/test_*.py": (".github/workflows/os.yml", "discover -s .github/tests -p 'test_*.py'"),
    ".github/release/test_*.py": (".github/workflows/os.yml", "discover -s .github/release -p 'test_*.py'"),
    ".github/storage/test_*.py": (".github/workflows/storage.yml", "discover -s .github/storage -p 'test_*.py'"),
    ".github/runner/test_*.py": (".github/workflows/os.yml", "discover -s .github/runner -p 'test_*.py'"),
    "proofs/code/test_*.py": (".github/workflows/proofs.yml", "-p 'test_check_source.py'"),
    # the window's Monty tests: the monty-ui and monty-w9-ui checks copy and run them
    "app/web/kit/monty.test.mjs": ("tests/default.nix", "${../app/web/kit/monty.test.mjs}"),
    "app/web/kit/within.test.mjs": ("tests/default.nix", "${../app/web/kit/within.test.mjs}"),
    "app/web/monty/model.test.mjs": ("tests/default.nix", "${../app/web/monty/model.test.mjs}"),
    "app/web/screens/monty-w9.test.mjs": ("tests/default.nix", "${../app/web/screens/monty-w9.test.mjs}"),
    "app/web/screens/pages/cell.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/cell.test.mjs}"),
    "app/web/screens/pages/edits.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/edits.test.mjs}"),
    "app/web/screens/pages/files.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/files.test.mjs}"),
    "app/web/screens/pages/icons.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/icons.test.mjs}"),
    "app/web/screens/pages/kinds.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/kinds.test.mjs}"),
    "app/web/screens/pages/links.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/links.test.mjs}"),
    "app/web/screens/pages/take.test.mjs": ("tests/default.nix", "${../app/web/screens/pages/take.test.mjs}"),
    "app/web/screens/photos/added.test.mjs": ("tests/default.nix", "${../app/web/screens/photos/added.test.mjs}"),
    "app/web/screens/settings/box-meta.test.mjs": ("tests/default.nix", "${../app/web/screens/settings/box-meta.test.mjs}"),
    "app/web/screens/settings/about-text.test.mjs": ("tests/default.nix", "${../app/web/screens/settings/about-text.test.mjs}"),
    "tests/movies/player.test.mjs": (".github/tests/test_web.py", "tests/movies/player.test.mjs"),
    "tests/web/example_screen.test.mjs": (".github/tests/test_web.py", "tests/web/example_screen.test.mjs"),
    "tests/web/app.test.mjs": (".github/tests/test_web.py", "tests/web/app.test.mjs"),
    "tests/web/markdown.test.mjs": (".github/tests/test_web.py", "tests/web/markdown.test.mjs"),
    "tests/alerts/boxes-list.sh": ("tests/default.nix", "${./alerts/boxes-list.sh}"),
    "tests/alerts/power.sh": ("tests/default.nix", "${./alerts/power.sh}"),
    "tests/ci/queue.sh": ("tests/default.nix", "${./ci/queue.sh}"),
    "tests/ci/plan-repository.sh": (".github/workflows/os.yml", "bash tests/ci/plan-repository.sh"),
    "tests/prebuilt.sh": (".github/actions/vm-test/action.yml", "bash tests/prebuilt.sh take"),
    "tests/no-addresses.sh": ("tests/default.nix", "${./no-addresses.sh}"),
    "tests/firmware.sh": ("tests/default.nix", "${./firmware.sh}"),
    "tests/git/site-test.sh": ("tests/default.nix", "${./git/site-test.sh}"),
    "tests/photos/video-test.sh": ("tests/default.nix", "${./photos/video-test.sh}"),
    # helpers and scripts a person runs, not tests of their own
    "tests/photos/samples.sh": (".github/workflows/app.yml", "bash tests/photos/samples.sh"),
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
    "tests/updates/sim/fake.sh": (".github/workflows/os.yml", "tests/updates/sim/sim.py"),
    "tests/disks/sim/fake.sh": (".github/workflows/os.yml", "tests/disks/sim/sim.py"),
}

# scripts under tests/ that nothing runs, and why not: everything else under
# tests/ that is Python or JavaScript is read by a check (a VM test's
# <area>/<name>.py, a helper a .nix or .sh names), as Scripts holds
UNUSED = {
    # a debugging run of the Windows guest that ends by raising; no check
    # names it (docs/internal/windows-runner-handoff.md)
    "tests/ci/ci-vm-windows-debug.py": "a debugging script, not a test",
    # the unlock service's first stand-in; the VM tests run the real Worker
    # (tests/disks/worker.nix) and nothing has read this since
    "tests/unlock/worker.py": "superseded by workers/unlock/worker.js",
    # a tuned adapter's making, on the laptop with a GPU and a teacher model
    # (tests/monty/tuning/README.md)
    "tests/monty/tuning/distill_label.py": "by hand: a GPU and a teacher model",
    "tests/monty/tuning/train_lora.py": "by hand: a GPU",
}

# the crates each check of os.yml's rust-checks tests (app.yml and storage.yml
# name theirs with -p)
CHECKED = {
    "core/accounts/package.nix": "accounts accounts-core accounts-guests accounts-keys accounts-mail-test accounts-order accounts-worker",
    "core/ci/package.nix": "ci-client ci-core ci-executor ci-workflow",
    "core/cli/package.nix": "cli",
    "core/compute/package.nix": "compute-box compute-core compute-program",
    "core/control/package.nix": "control-agent control-core control-jobs control-worker",
    "core/feed/package.nix": "feed",
    "core/games/package.nix": "games-box games-core games-mods games-runner",
    "core/buckets/package.nix": "buckets buckets-files",
    "core/git/package.nix": "git git-box git-core git-testing git-view",
    "core/mail/package.nix": "mail mail-box mail-core",
    "core/movies/package.nix": "movies-convert movies-core movies-monty movies-store",
    "core/network/package.nix": "network network-testing",
    "core/pages/package.nix": "pages-core pages-engine",
    "core/photos/package.nix": "photos-codecs photos-core photos-import photos-monty photos-render photos-store",
    "core/updates/provenance/package.nix": "provenance",
    "tests/default.nix": "updates-core",
}
NAMES = {"cli": "commonty"}
TEST = re.compile(r"#\[(tokio::)?test\b|proptest!")


def text(path):
    return (ROOT / path).read_text()


def workflows():
    return "\n".join(p.read_text() for p in sorted(WORKFLOWS.glob("*.yml")))


def checks():
    """name -> whether it is a NixOS test, as vm.yml reads them"""
    spec = importlib.util.spec_from_file_location("vm_order", ROOT / ".github/vm-order.py")
    order = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(order)
    return order.checks(text("tests/default.nix"))


def named():
    return set(re.findall(r"checks\.x86_64-linux\.([a-z0-9-]+)", workflows()))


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
                         and n not in BUILT_BY_VM_TESTS)
        self.assertEqual(missing, [], "add each to a workflow (os.yml, checks or rust-checks), or say why not")

    def test_the_lists_hold_only_what_is_there(self):
        names, ran = checks(), named()
        for n in [*ELSEWHERE, *ALLOWED, *BUILT_BY_VM_TESTS]:
            self.assertIn(n, names, n)
        for n in ALLOWED:
            self.assertNotIn(n, ran, f"{n} is run now: take it off the list")
        for n, (workflow, line) in ELSEWHERE.items():
            self.assertIn(line, (WORKFLOWS / workflow).read_text(), n)
        for n in ran:
            self.assertIn(n, names, f"a workflow names {n}, which is no check")

    @unittest.skipUnless(shutil.which("nix") or os.environ.get("VM_PLAN_NEEDS_NIX"), "no nix")
    def test_the_names_read_are_the_flake_s(self):
        def flake(apply):
            done = subprocess.run(
                ["nix", "eval", "--json", "--no-write-lock-file", f"git+file://{ROOT}?shallow=1#checks.x86_64-linux",
                 "--apply", apply], capture_output=True, text=True)
            # what nix said, when it failed: its exit status alone told nobody why
            self.assertEqual(done.returncode, 0, f"nix eval --apply {apply!r} ended with {done.returncode}:\n{done.stderr[-6000:]}")
            return json.loads(done.stdout)

        read = checks()
        self.assertEqual(sorted(read), sorted(flake("builtins.attrNames")))
        # a NixOS test has a driver: vm.yml runs exactly these
        self.assertEqual(sorted(n for n, vm in read.items() if vm),
                         sorted(flake("cs: builtins.filter (n: cs.${n} ? driverInteractive) (builtins.attrNames cs)")))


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
        # app.yml tests the units units.py names: every crate on main
        if 'cargo test $NORUN "${p[@]}"' in text(".github/workflows/app.yml"):
            ran |= set(units.graph()[0].values())
        for package, short in CHECKED.items():
            for s in short.split():
                name = NAMES.get(s, "commonty" if s == "agent" else f"commonty-{s}")
                self.assertIn(name, text(package), f"{package} does not build {name}")
                ran.add(name)
        missing = sorted(n for n, (_, tests) in crates().items() if tests and n not in ran)
        self.assertEqual(missing, [], "no workflow runs these crates' tests")

    def test_a_package_check_has_its_integration_tests_in_its_source(self):
        """a fileset without tests/ leaves them out without a word"""
        all_crates, left = crates(), []
        for package, short in CHECKED.items():
            body = text(package)
            for s in short.split():
                name = NAMES.get(s, f"commonty-{s}")
                folder = all_crates[name][0]
                if not glob.glob(f"{ROOT}/{folder}/tests/*.rs") or package == "tests/default.nix":
                    continue
                sub = os.path.relpath(folder, os.path.dirname(package))
                wanted = "./tests" if sub == "." else f"./{sub}/tests"
                if wanted not in body and '(dir + "/tests")' not in body:
                    left.append(f"{package} leaves out {folder}/tests")
        self.assertEqual(left, [])


if __name__ == "__main__":
    unittest.main()
