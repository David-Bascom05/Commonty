"""A check is left out only where its very derivation passed in a green run of
our own; any doubt builds it (docs/design/ci.md, The flake's checks).

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""
import contextlib
import io
import json
import os
import pathlib
import re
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
    def build(self, record, found=DRVS, red=False):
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
            ended = nixchecks.build(str(at), str(to))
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
    def record(self, run, listed, same=True, before=(OTHER,)):
        def ran(args, **_):
            if args[1] == "api":
                return subprocess.CompletedProcess(args, 0, json.dumps({"workflow_runs": [run]}))
            if listed is None:
                return subprocess.CompletedProcess(args, 1)
            pathlib.Path(args[-1], "passed").write_bytes(listed if isinstance(listed, bytes) else "\n".join(listed).encode())
            return subprocess.CompletedProcess(args, 0)

        with tempfile.TemporaryDirectory() as d, mock.patch.object(nixchecks.subprocess, "run", ran), \
                mock.patch.object(nixchecks, "same_rules", lambda shas: set(shas) if same else set()), mock.patch.dict(os.environ, GITHUB_REPOSITORY="o/r"), \
                contextlib.redirect_stdout(io.StringIO()):
            at = pathlib.Path(d, "record")
            at.write_text("\n".join(before))
            nixchecks.record(str(at))
            return at.read_text().split()

    def test_a_green_run_of_ours_counts_and_no_other(self):
        new = DRVS["worker"]
        self.assertEqual(self.record(green(), [new, OTHER]), [OTHER, new])
        for why, run, same in (("red", green(conclusion="failure"), True), ("cancelled", green(conclusion="cancelled"), True),
                                 ("still going", green(conclusion=None), True), ("by other rules than main's", green(), False),
                                 ("a fork's", green(head_repository={"id": 2}), True), ("a deleted fork's", green(head_repository=None), True),
                                 ("a pull request's", green(event="pull_request"), True), ("a push's", green(event="push"), True),
                                 ("another workflow's", green(path=".github/workflows/mine.yml"), True)):
            self.assertEqual(self.record(run, [new], same), [OTHER], why)

    def test_a_list_that_is_none_adds_nothing(self):
        for listed in (None, b"\xff\x00", ["worker", "../x.drv", "/nix/store/x.drv"], [*DRVS.values(), OTHER.replace("z", "y")]):
            self.assertEqual(self.record(green(), listed), [OTHER], listed)

    def test_a_run_counts_when_what_its_job_is_made_of_is_main_s(self):
        with tempfile.TemporaryDirectory() as d:
            up, here = f"{d}/up", f"{d}/here"

            def git(*args, at=up):
                return subprocess.run(["git", "-C", at, "-c", "user.name=t", "-c", "user.email=t@example.invalid", *args],
                                      check=True, capture_output=True, text=True).stdout.strip()

            def commit(name, text="", on=None):
                if on:
                    git("checkout", "-qb", on, "main")
                at = pathlib.Path(up, name)
                at.parent.mkdir(parents=True, exist_ok=True)
                at.write_text(text)
                git("add", "-A")
                git("commit", "-qm", name)
                return git("rev-parse", "HEAD")

            subprocess.run(["git", "init", "-qb", "main", up], check=True)
            git("config", "uploadpack.allowAnySHA1InWant", "true")
            for f in nixchecks.DECIDES:
                commit(f"{f}/action.yml" if f.endswith("nix-crates") else f, "main's")
            base = git("rev-parse", "HEAD")
            app, tests = commit("app/a", on="app"), commit(".github/tests/test_a.py", on="tests")
            other = [commit(f"{f}/action.yml" if f.endswith("nix-crates") else f, "another", on=f"other{n}") for n, f in enumerate(nixchecks.DECIDES)]
            more = commit(".github/actions/nix-crates/more.sh", on="more")
            git("checkout", "-q", "main")
            # as os.yml has it, one commit deep, and as passed.yml has it, whole
            for depth in (["--depth=1"], []):
                subprocess.run(["rm", "-rf", here], check=True)
                subprocess.run(["git", "clone", "-q", *depth, "-b", "app", f"file://{up}", here], check=True)
                with mock.patch.object(nixchecks, "ROOT", here):
                    self.assertEqual(nixchecks.same_rules([base, app, tests, *other, more, "f" * 40]), {base, app, tests})
                    self.assertEqual(nixchecks.same_rules([]), set())
            # main moves on: what ran by its old rules counts no more
            commit(nixchecks.DECIDES[1], "changed")
            with mock.patch.object(nixchecks, "ROOT", here):
                self.assertEqual(nixchecks.same_rules([base, app]), set())
                git("remote", "set-url", "origin", f"{d}/gone", at=here)
                self.assertEqual(nixchecks.same_rules([base]), set())

    def test_the_rules_are_all_that_the_job_runs(self):
        job = re.search(r"(?ms)^  checks:\n(.*?)^  \w[\w-]*:$", (nixchecks.ROOT / ".github/workflows/os.yml").read_text())[1]
        used = set(re.findall(r"(?<![\w/])(?:\./)?(\.github/[\w./-]+)", re.sub(r"(?m)^ *#.*$", "", job)))
        self.assertLess({".github/nixchecks.py", ".github/release/gate.py"}, used)
        self.assertEqual(used - set(nixchecks.DECIDES) - {".github/"}, set())
        for f in nixchecks.DECIDES:
            self.assertTrue((nixchecks.ROOT / f).exists(), f)

    def test_main_builds_what_no_run_has_and_adds_it(self):
        for ended, wrote in ((0, [OTHER, DRVS["worker"]]), (1, [OTHER])):
            def build(record, to):
                self.assertEqual(nixchecks.names(record), [OTHER])
                if ended == 0:
                    nixchecks.write(to, [DRVS["worker"]])
                return ended
            with tempfile.TemporaryDirectory() as d, mock.patch.object(nixchecks, "build", build):
                at = pathlib.Path(d, "record")
                at.write_text(OTHER)
                self.assertEqual(nixchecks.missing(str(at)), ended)
                self.assertEqual(at.read_text().split(), wrote)

    def test_main_builds_nothing_where_a_green_run_had_its_very_files(self):
        trees = {"HEAD": "t1", "a" * 40: "t1", "b" * 40: "t2"}
        with mock.patch.object(nixchecks, "git", lambda _, what: subprocess.CompletedProcess([], 0, trees[what.split("^")[0]] + "\n")):
            for shas, said in ((["b" * 40, "a" * 40], True), (["b" * 40], False), ([], False)):
                with mock.patch.object(nixchecks, "green", lambda: [green(head_sha=s) for s in shas]):
                    self.assertEqual(nixchecks.tested(), said)

    def test_only_main_records(self):
        by = {p.name: p.read_text() for p in (nixchecks.ROOT / ".github/workflows").glob("*.yml")}
        # os.yml's reads the green runs for itself, and keeps nothing for others
        self.assertEqual(sorted(n for n, t in by.items() if "nixchecks.py record" in t), ["os.yml", "passed.yml"])
        self.assertNotIn("cache/save", by["os.yml"])
        self.assertIn("    if: github.ref == 'refs/heads/main'\n", by["passed.yml"])
        self.assertIn("    if: github.ref == 'refs/heads/main' && needs.passed.outputs.tested == 'false'\n", by["passed.yml"])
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
