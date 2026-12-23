#!/usr/bin/env python3
# The VM tests vm.yml runs, one job each (docs/design/ci.md, VM tests), read
# from tests/default.nix without evaluating anything: their names, the longest
# first by .github/vm-times.json (minutes, updated by hand now and then), a
# test with no time first. .github/tests/test_checks_run.py holds the names to
# nix's own, in every queue run (os.yml).
#   vm-order.py        prints checks=<names> and windows=<the Windows guest tests>
import json
import pathlib
import re

ROOT = pathlib.Path(__file__).resolve().parent.parent


def checks(body):
    """name -> whether it is a NixOS test, from tests/default.nix's text"""
    body = body[body.index("\nin\n{\n") + len("\nin\n{\n"):]
    out = {}
    for m in re.finditer(r"^  ([a-z][a-z0-9-]*) =(.*(?:\n(?:   .*|)$)*)", body, re.M):
        value = m.group(2).strip()
        out[m.group(1)] = bool(re.match(r"(vm |fromEnrolled|enrolled\b)|.*runNixOSTest", value, re.S))
    for m in re.finditer(r"^  inherit ([a-z0-9 -]+);", body, re.M):
        out.update(dict.fromkeys(m.group(1).split(), True))  # the let's VM tests
    return out


def order(names, times):
    # unknown first, then the longest; ties keep the given order
    return sorted(names, key=lambda c: (c in times, -times.get(c, 0)))


def main():
    names = [n for n, vm in checks((ROOT / "tests/default.nix").read_text()).items() if vm]
    try:
        times = json.loads((ROOT / ".github/vm-times.json").read_text())
    except (OSError, ValueError) as e:
        times = {}
        print(f"::warning::no test times, the order is as listed: {e}")
    # the Windows guest tests run in vm-windows, outside vm-required
    windows = [n for n in names if n.startswith("ci-vm-windows")]
    rest = order([n for n in names if n not in windows], times)
    if not rest or not windows:
        raise SystemExit("::error::no VM tests found in tests/default.nix")
    print(f"checks={json.dumps(rest, separators=(',', ':'))}")
    print(f"windows={json.dumps(windows, separators=(',', ':'))}")


if __name__ == "__main__":
    main()
