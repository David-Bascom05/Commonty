"""A check is left out only where its very derivation passed in a merged run of
our own; any doubt builds it (docs/design/ci.md, The flake's checks).

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""
import contextlib
import io
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import changes  # noqa: E402
import nixchecks  # noqa: E402

DRVS = {n: f"/nix/store/{i:032d}-{n}.drv" for i, n in enumerate(nixchecks.CHECKS)}
EVERY = [f"{d}^*" for d in DRVS.values()]
OTHER = f"/nix/store/{'z' * 32}-other.drv"


class Build(unittest.TestCase):
    def build(self, record, found=DRVS, red=False, part=""):
        """What was built, how it ended, and the list it left"""
        asked = []

        def run(args, **_):
            if args[:2] == ["nix", "eval"]:
                return subprocess.CompletedProcess(args, 0 if found else 1, json.dumps({n: {"drv": d} for n, d in (found or {}).items()}))
            asked.extend(a for a in args[2:] if not a.startswith("-"))
            return subprocess.CompletedProcess(args, 1 if red else 0)

        with tempfile.TemporaryDirectory() as d, mock.patch.object(nixchecks.subprocess, "run", run), \
                contextlib.redirect_stdout(io.StringIO()):
            at, to = pathlib.Path(d, "record"), pathlib.Path(d, "list/passed")
            if record is not None:
                at.write_bytes(record if isinstance(record, bytes) else "\n".join(record).encode())
            ended = nixchecks.build(str(at), str(to), part)
            return asked, ended, to.read_text().split() if to.exists() else None

    def test_what_passed_is_left_out_and_nothing_else(self):
        passed = [d for n, d in DRVS.items() if n != "buckets"]
        self.assertEqual(self.build([*passed, OTHER]), ([f"{DRVS['buckets']}^*"], 0, [DRVS["buckets"]]))
        # it says what it built itself, never what the record told it
        self.assertEqual(self.build(list(DRVS.values())), ([], 0, []))

    def test_any_doubt_builds_everything(self):
        for record in (None, [], b"\xff\xfe\x00", ["<html>"], [d.upper() for d in DRVS.values()]):
            self.assertEqual(self.build(record), (EVERY, 0, list(DRVS.values())), record)
        # nothing evaluated: each by its name, so that Nix says what is wrong
        asked, _, wrote = self.build(list(DRVS.values()), found=None)
        self.assertEqual(([a.rsplit(".", 1)[1] for a in asked], wrote), (nixchecks.CHECKS, []))

    def test_every_check_is_in_one_part_and_every_part_has_a_machine(self):
        self.assertEqual(sorted(sum(nixchecks.PARTS.values(), [])), sorted(nixchecks.CHECKS))
        os_yml = (nixchecks.ROOT / ".github/workflows/os.yml").read_text()
        self.assertIn(f"        part: [{', '.join(nixchecks.PARTS)}]\n", os_yml)
        for part, checks in nixchecks.PARTS.items():
            self.assertTrue(checks, part)
            self.assertEqual(self.build(None, part=part), ([f"{DRVS[n]}^*" for n in checks], 0, [DRVS[n] for n in checks]))

    def test_a_script_s_red_test_ends_the_step_red(self):
        os_yml = (nixchecks.ROOT / ".github/workflows/os.yml").read_text()
        step = os_yml.split("- name: Checks, and the scripts' own tests")[1].split("        run: |\n")[1].split("      # main takes it")[0]
        with tempfile.TemporaryDirectory() as d:
            fake = pathlib.Path(d, "python3")
            for part, red, wants in (("rest", ".github/tests", 1), ("rest", ".github/storage", 1), ("rest", "nixchecks", 1), ("rest", "none", 0),
                                     ("workers", ".github/tests", 0), ("workers", "nixchecks", 1)):
                fake.write_text(f"#!/bin/sh\ncase \"$*\" in *{red}*) exit 1;; esac\n")
                fake.chmod(0o755)
                ended = subprocess.run(["bash", "-e", "-c", step], capture_output=True, cwd=d,
                                       env={**os.environ, "PATH": f"{d}:{os.environ['PATH']}", "RUNNER_TEMP": d, "PART": part, "RECORD": ""})
                self.assertEqual(ended.returncode, wants, (part, red, ended.stdout))

    def test_a_complete_run_takes_no_record(self):
        self.assertEqual(nixchecks.names(""), [])
        os_yml = (nixchecks.ROOT / ".github/workflows/os.yml").read_text()
        self.assertIn("RECORD: ${{ inputs.base && format('{0}/passed/checks', runner.temp) }}\n", os_yml)
        self.assertIn('nixchecks.py build "$RECORD" ', os_yml)

    def test_a_red_run_leaves_no_list(self):
        self.assertEqual(self.build(None, red=True), (EVERY, 1, None))


def green(**more):
    return {"id": 1, "head_sha": "a" * 40, "conclusion": "success", "event": "workflow_dispatch", "path": ".github/workflows/os.yml",
            "head_repository": {"id": 1}, "repository": {"id": 1}, **more}


class Record(unittest.TestCase):
    def record(self, run, listed, merged=True, before=(OTHER,), folders=("nix-passed",)):
        def ran(args, **_):
            if args[1] == "api":
                return subprocess.CompletedProcess(args, 0, json.dumps({"workflow_runs": [run]}))
            if listed is None:
                return subprocess.CompletedProcess(args, 1)
            # as gh does with a pattern: each artifact in a folder of its name
            for i, name in enumerate(folders):
                pathlib.Path(args[-1], name).mkdir()
                some = listed if isinstance(listed, bytes) else "\n".join(listed[i::len(folders)]).encode()
                pathlib.Path(args[-1], name, "passed").write_bytes(some)
            return subprocess.CompletedProcess(args, 0)

        with tempfile.TemporaryDirectory() as d, mock.patch.object(nixchecks.subprocess, "run", ran), \
                mock.patch.object(nixchecks, "merged", lambda sha: merged), mock.patch.dict(os.environ, GITHUB_REPOSITORY="o/r"), \
                contextlib.redirect_stdout(io.StringIO()):
            at = pathlib.Path(d, "record")
            at.write_text("\n".join(before))
            nixchecks.record(str(at))
            return at.read_text().split()

    def test_a_merged_green_run_of_ours_counts_and_no_other(self):
        new = DRVS["worker"]
        self.assertEqual(self.record(green(), [new, OTHER]), [OTHER, new])
        # and what every one of its parts built
        parts = [f"nix-passed-{p}" for p in nixchecks.PARTS]
        self.assertEqual(sorted(self.record(green(), list(DRVS.values()), before=(), folders=parts)), sorted(DRVS.values()))
        for why, run, merged in (("red", green(conclusion="failure"), True), ("cancelled", green(conclusion="cancelled"), True),
                                 ("still going", green(conclusion=None), True), ("not merged", green(), False),
                                 ("a fork's", green(head_repository={"id": 2}), True), ("a deleted fork's", green(head_repository=None), True),
                                 ("a pull request's", green(event="pull_request"), True), ("a push's", green(event="push"), True),
                                 ("another workflow's", green(path=".github/workflows/mine.yml"), True)):
            self.assertEqual(self.record(run, [new], merged), [OTHER], why)

    def test_a_list_that_is_none_adds_nothing(self):
        for listed in (None, b"\xff\x00", ["worker", "../x.drv", "/nix/store/x.drv"], [*DRVS.values(), OTHER.replace("z", "y")]):
            self.assertEqual(self.record(green(), listed), [OTHER], listed)

    def test_a_run_is_merged_when_its_commits_and_the_rules_are_main_s(self):
        with tempfile.TemporaryDirectory() as d:
            def git(*args):
                return subprocess.run(["git", "-C", d, "-c", "user.name=t", "-c", "user.email=t@example.invalid", *args],
                                      check=True, capture_output=True, text=True).stdout.strip()

            def commit(name, text=""):
                at = pathlib.Path(d, name)
                at.parent.mkdir(parents=True, exist_ok=True)
                at.write_text(text)
                git("add", "-A")
                git("commit", "-qm", name)
                return git("rev-parse", "HEAD")

            git("init", "-qb", "main")
            commit(".github/nixchecks.py")
            git("checkout", "-qb", "change")
            change = commit("a")
            git("checkout", "-qb", "together", "main")
            git("merge", "-q", "--no-ff", "-m", "together", "change")
            together = git("rev-parse", "HEAD")
            unmerged = commit("b")
            git("checkout", "-qb", "slipped", together)
            pathlib.Path(d, "c").write_text("its own")
            git("add", "-A")
            git("commit", "-q", "--amend", "--no-edit")
            slipped = git("rev-parse", "HEAD")
            git("checkout", "-q", "main")
            with mock.patch.object(nixchecks, "ROOT", d):
                self.assertFalse(nixchecks.merged(together))
                git("merge", "-q", "--no-ff", "-m", "main", "change")
                self.assertTrue(nixchecks.merged(together) and nixchecks.merged(change))
                self.assertFalse(nixchecks.merged(unmerged) or nixchecks.merged("f" * 40))
                # a merge that holds more than what it merges
                self.assertFalse(nixchecks.merged(slipped))
                commit(".github/nixchecks.py", "changed")
                self.assertFalse(nixchecks.merged(together))

    def test_only_main_records(self):
        by = {p.name: p.read_text() for p in (nixchecks.ROOT / ".github/workflows").glob("*.yml")}
        self.assertEqual([n for n, t in by.items() if "nixchecks.py record" in t], ["passed.yml"])
        self.assertIn("    if: github.ref == 'refs/heads/main'\n", by["passed.yml"])
        # main builds and tests nothing
        self.assertNotIn("nix-action", by["passed.yml"])
        self.assertNotIn("nixchecks", by["release.yml"] + by["package.yml"])


class Steps(unittest.TestCase):
    def test_the_steps_a_change_starts(self):
        for files, flake, disks in ((["app/web/app.js", "core/storage/store/src/lib.rs"], False, False),
                                    (["tests/default.nix"], True, False), (["flake.lock"], True, False),
                                    (["fleet/boxes/home1.json"], True, False), (["core/cli/Cargo.toml"], True, False),
                                    (["os/base/disks/unlock/enrol.sh"], False, True), ([".github/workflows/os.yml"], True, True), (None, True, True)):
            with mock.patch.object(changes, "between", lambda *_: files):
                self.assertEqual(changes.steps("b" * 40, "c" * 40), {"flake": flake, "disks": disks}, files)
        self.assertEqual(changes.steps("", "c" * 40), {"flake": True, "disks": True})


if __name__ == "__main__":
    unittest.main()
