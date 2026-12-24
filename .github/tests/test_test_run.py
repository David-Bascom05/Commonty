"""test-run.py runs cargo's test binaries several at a time: all of them, each
as cargo would, and any failure fails."""
import contextlib
import importlib.util
import io
import os
import sys
import unittest
from pathlib import Path
from unittest import mock

spec = importlib.util.spec_from_file_location("test_run", Path(__file__).resolve().parents[1] / "test-run.py")
test_run = importlib.util.module_from_spec(spec)
with mock.patch.object(sys, "path", list(sys.path)):
    spec.loader.exec_module(test_run)


def run(package, stem, code):
    return {"argv": [sys.executable, "-c", code, f"/t/{stem}-0123"], "cwd": str(Path(__file__).parent),
            "env": dict(os.environ, CARGO_PKG_NAME=package)}


class TestRun(unittest.TestCase):
    def test_every_binary_runs_where_and_how_cargo_said_and_failures_are_named(self):
        def fake(stem, code):
            r = run("p", stem, f"import os; print('{stem} in', os.path.basename(os.getcwd())); raise SystemExit({code})")
            r["argv"], r["stem"] = r["argv"][:3], stem
            return r

        out = io.TextIOWrapper(io.BytesIO())
        with contextlib.redirect_stdout(out), mock.patch.object(test_run, "name", lambda r: f"p/{r['stem']}"):
            failed = test_run.run_all([fake("a", 0), fake("b", 3), fake("c", 0)], jobs=2)
        out.flush()
        text = out.buffer.getvalue().decode()
        for stem in "abc":
            self.assertIn(f"{stem} in tests", text)
        self.assertEqual(failed, ["p/b (exit 3)"])

    def test_a_split_binary_s_tests_each_run_in_exactly_one_part(self):
        tests = [f"t{i}" for i in range(10)]
        run_ = {"argv": ["/t/net-0123", "--skip", "e2e"], "cwd": ".", "env": {"CARGO_PKG_NAME": "commonty-storage-net"}}
        listing = "".join(f"{t}: test\n" for t in tests) + "a_bench: benchmark\n"
        with mock.patch.object(test_run.subprocess, "check_output", return_value=listing) as listed:
            parts = test_run.split(run_)
        self.assertEqual(listed.call_args.args[0], [*run_["argv"], "--list", "--format", "terse"])
        self.assertEqual(len(parts), 4)
        self.assertTrue(all(p["argv"][1] == "--exact" for p in parts))
        self.assertEqual(sorted(t for p in parts for t in p["argv"][2:]), tests)
        # fewer tests than parts: no part with no name, which would run them all
        with mock.patch.object(test_run.subprocess, "check_output", return_value="one: test\n"):
            self.assertEqual([p["argv"][1:] for p in test_run.split(run_)], [["--exact", "one"]])
        # a filter of its own, or another binary: whole, as cargo asked for it
        for other in (dict(run_, argv=["/t/net-0123", "reads"]), dict(run_, env={"CARGO_PKG_NAME": "x"})):
            self.assertEqual(test_run.split(other), [other])

    def test_the_longest_go_first(self):
        runs = [run("x", stem, "") for stem in ("quick", "powercut", "net")]
        for r in runs:
            r["argv"] = [r["argv"][3]]
        runs[2]["env"]["CARGO_PKG_NAME"] = "commonty-storage-net"
        self.assertEqual([test_run.name(r) for r in sorted(runs, key=test_run.rank)],
                         ["commonty-storage-net/net", "x/powercut", "x/quick"])


if __name__ == "__main__":
    unittest.main()
