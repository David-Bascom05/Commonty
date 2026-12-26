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

    def test_the_tests_folders_are_in_memory_while_there_is_enough(self):
        for free, want in ((8 << 30, "/dev/shm"), (1 << 30, None)):
            with mock.patch.object(test_run.shutil, "disk_usage", lambda _: mock.Mock(free=free)), \
                    mock.patch.object(test_run.os.path, "isdir", lambda _: True), \
                    mock.patch.object(test_run.os, "access", lambda *_: True):
                self.assertEqual(test_run.memory(), want)

    def test_a_doctest_s_own_result_is_cargo_s_on_windows_too(self):
        said = [sys.executable, "-c", "raise SystemExit(3)", "rustdoctest"]
        with mock.patch.object(test_run.os, "name", "nt"), mock.patch.object(test_run.subprocess, "call", lambda argv: 3), \
                self.assertRaises(SystemExit) as end:
            test_run.record("nowhere", ["C:/rustdoctest1/a.exe", *said])
        self.assertEqual(end.exception.code, 3)

    def test_where_each_system_s_folders_go(self):
        for platform, want in (("win32", ("D:/t", ["TMP", "TEMP"])), ("darwin", (None, [])), ("linux", ("/dev/shm", ["TMPDIR"]))):
            with mock.patch.object(test_run.sys, "platform", platform), mock.patch.object(test_run, "memory", lambda: "/dev/shm"), \
                    mock.patch.dict(os.environ, {"RUNNER_TEMP": "D:/t"}):
                self.assertEqual(test_run.folder(), want)

    def test_the_longest_go_first(self):
        runs = [run("x", stem, "") for stem in ("quick", "powercut", "net")]
        for r in runs:
            r["argv"] = [r["argv"][3]]
        runs[2]["env"]["CARGO_PKG_NAME"] = "commonty-storage-net"
        self.assertEqual([test_run.name(r) for r in sorted(runs, key=test_run.rank)],
                         ["commonty-storage-net/net", "x/powercut", "x/quick"])


if __name__ == "__main__":
    unittest.main()
