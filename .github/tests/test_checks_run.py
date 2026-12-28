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
BY_CARGO = {"app-audit", "provenance", "updates"}
# and every package built with its tests
WITH_TESTS = re.compile(r"(?m)^  ([\w-]+) = pkgs\.callPackage \S+ \{ runTests = true; \};")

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

# folders whose *.test.mjs are found and run by themselves, at any depth: a new
# one needs no line anywhere. (the file that finds them, its line)
FOUND = {
    "app/web": ("tests/default.nix", "find web -name '*.test.mjs'"),
    "tests/kit": (".github/tests/test_web.py", '"tests/kit"'),
    "tests/movies": (".github/tests/test_web.py", '"tests/movies"'),
    "tests/web": (".github/tests/test_web.py", '"tests/web"'),
}

# what starts tests: the workflows, the checks' list, and what app.yml walks with
STARTS = ["tests/default.nix", "app/check-native-ui.sh"]
# folders whose test_*.py os.yml finds and runs
PYTHON = "for d in tests release runner storage"

TEST = re.compile(r"#\[(tokio::)?test\b|proptest!")


def text(path):
    return (ROOT / path).read_text()


def reached(files):
    """The files that something which runs names: a script by its folder and
    name, or by its name alone from its own folder or when no other has it.
    Comments name nothing"""
    todo = [w for w in files if w in STARTS or w.startswith(".github/workflows/")]
    todo += [f for f in files if re.fullmatch(r"\.github/(tests|release|runner|storage)/test_\w+\.py", f) and PYTHON in text(".github/workflows/os.yml")]
    seen, rest = set(todo), {f for f in files if f.startswith(("tests/", "workers/", "proofs/", ".github/"))}
    of = {}
    for f in rest:
        of.setdefault(os.path.basename(f), []).append(f)
    while todo:
        at = todo.pop()
        # this file's own lists run nothing
        if not at.endswith((".nix", ".sh", ".py", ".yml", ".mjs", ".js")) or at == ".github/tests/test_checks_run.py":
            continue
        said = re.sub(r"(?m)(^|\s)(#|//).*$", "", (ROOT / at).read_text(errors="replace"))
        for path in set(re.findall(r"[\w./-]*\w", said)):
            folder, _, name = path.rpartition("/")
            for f in of.get(name, ()):
                beside = os.path.dirname(f) == os.path.dirname(at) or len(of[name]) == 1
                if f not in seen and (beside or folder and os.path.basename(folder) == f.split("/")[-2]):
                    seen.add(f)
                    todo.append(f)
    return seen


def by_hand(f):
    """Why nobody but a person runs it, as the script itself says at its top"""
    said = re.search(r"(?m)^# By hand: (.+)$", "\n".join(text(f).splitlines()[:12]))
    return said and said[1]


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
                         and n not in BUILT_BY_VM_TESTS and n not in BY_CARGO
                         and n not in WITH_TESTS.findall(text("tests/default.nix")))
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
        files = subprocess.run(["git", "-C", str(ROOT), "ls-files", "-co", "--exclude-standard"], capture_output=True, text=True, check=True).stdout.split("\n")
        files = [f for f in files if f and (ROOT / f).is_file()]
        for where, line in FOUND.values():
            self.assertIn(line, text(where))
        ran = reached(files)
        for f in files:
            name = os.path.basename(f)
            if name.endswith(".test.mjs"):
                self.assertIn("node:test", text(f), f"{f} holds no test node would run")
                if any(f.startswith(d + "/") for d in FOUND):
                    continue
            elif not (re.fullmatch(r"test_.*\.py|.*_test\.py", name) or f.startswith("tests/") and name.endswith(".sh")):
                continue
            if by_hand(f):
                self.assertFalse(f in ran, f"{f} is run by a check now: take its By hand line out")
                continue
            self.assertTrue(f in ran, f"nothing runs {f}: name it in a check or a workflow, or say at its top `# By hand: ` and why")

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
            if not used and not by_hand(f):
                left.append(f)
        self.assertEqual(left, [], "nothing reads these: a check, or `# By hand: ` and why at its top")

    def test_every_crate_s_tests_are_run(self):
        ran = set(re.findall(r"-p (commonty[a-z-]*)", workflows()))
        # a complete run's plan (changes.py): app.yml's linux job, and storage's
        with mock.patch.object(changes.History, "runs", []):
            ran |= set(changes.plan("app", "", "HEAD")["linux"].split()) | set(changes.STORAGE)
        missing = sorted(n for n, (_, tests) in crates().items() if tests and n not in ran)
        self.assertEqual(missing, [], "no workflow runs these crates' tests")


if __name__ == "__main__":
    unittest.main()
