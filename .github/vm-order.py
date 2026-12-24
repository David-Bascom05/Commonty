#!/usr/bin/env python3
# The VM tests vm.yml runs, one job each (docs/design/ci.md, VM tests), read
# from tests/default.nix without evaluating anything: their names, the longest
# first, so that no long one is left alone at the end. A test's time is the
# longest its job took in vm.yml's last five runs, as vm.yml's times job read
# them from GitHub (VM_TIMES; this script holds no token); minutes from
# .github/vm-times.json where there are none. A test with no time at all goes
# first. .github/tests/test_checks_run.py holds the names to
# nix's own, in every queue run (os.yml).
#   vm-order.py        prints checks=<names> and windows=<the Windows guest tests>,
#                      and checks again in three: fixtures=, waiting=, alone=
import json
import os
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent


def checks(body):
    """name -> whether it is a NixOS test, from tests/default.nix's text"""
    body = body[body.index("\nin\n{\n") + len("\nin\n{\n"):]
    out = {}
    for m in re.finditer(r"^  ([a-z][a-z0-9-]*) =(.*(?:\n(?:   .*|)$)*)", body, re.M):
        value = m.group(2).strip()
        out[m.group(1)] = bool(re.match(r"(vm |fromEnrolled|enrolled(TestBuild)?\b)|.*runNixOSTest", value, re.S))
    for m in re.finditer(r"^  inherit ([a-z0-9 -]+);", body, re.M):
        out.update(dict.fromkeys(m.group(1).split(), True))  # the let's VM tests
    return out


def from_enrolled(body):
    """the tests that start from the installed box, from tests/default.nix"""
    return set(re.findall(r"^  ([a-z][a-z0-9-]*) = fromEnrolled", body, re.M))


def shared(rest, started):
    """(the boxes' own tests, those that wait for them, the rest), each in
    the given order. The first of the others starts at once, box or none: it is
    the longest, and a wait would be added to the run"""
    fixtures = [n for n in rest if n in ("enrolled", "enrolled-test-build")]
    others = [n for n in rest if n not in fixtures]
    waiting = [n for n in others[1:] if n in started] if fixtures else []
    return fixtures, waiting, [n for n in rest if n not in fixtures and n not in waiting]


def order(names, times):
    # unknown first, then the longest; ties keep the given order
    return sorted(names, key=lambda c: (c in times, -times.get(c, 0)))


def from_env():
    """seconds per test as vm.yml's times job read them from GitHub (VM_TIMES,
    JSON), {} when there are none"""
    try:
        got = json.loads(os.environ.get("VM_TIMES") or "{}")
    except ValueError:
        return {}
    return {k: int(v) for k, v in got.items() if isinstance(k, str) and isinstance(v, (int, float)) and v >= 0} \
        if isinstance(got, dict) else {}


def times_of(github, file_minutes):
    """seconds per test: GitHub's, else the file's minutes"""
    out = {n: m * 60 for n, m in file_minutes.items()}
    out.update(github)
    return out


def main():
    body = (ROOT / "tests/default.nix").read_text()
    names = [n for n, vm in checks(body).items() if vm]
    try:
        file_minutes = json.loads((ROOT / ".github/vm-times.json").read_text())
    except (OSError, ValueError) as e:
        file_minutes = {}
        print(f"::warning::no test times in the file: {e}", file=sys.stderr)
    times = times_of(from_env(), file_minutes)
    # the Windows guest tests run in vm-windows, outside vm-required
    windows = [n for n in names if n.startswith("ci-vm-windows")]
    rest = order([n for n in names if n not in windows], times)
    if not rest or not windows:
        raise SystemExit("::error::no VM tests found in tests/default.nix")
    print(f"checks={json.dumps(rest, separators=(',', ':'))}")
    print(f"windows={json.dumps(windows, separators=(',', ':'))}")
    fixtures, waiting, alone = shared(rest, from_enrolled(body))
    for key, names in (("fixtures", fixtures), ("waiting", waiting), ("alone", alone)):
        print(f"{key}={json.dumps(names, separators=(',', ':'))}")


if __name__ == "__main__":
    main()
