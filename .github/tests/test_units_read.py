# A crate's code or tests that read a file outside its folder: a change there
# must start its tests (units.py, READ_BY and TESTS_READ), and count in what
# an earlier pass stands for (units.reads)
import os
import re
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import units  # noqa: E402

NAMES, DEPS = units.graph()
# read, and left to the complete run: (unit, path) -> why; "x/" is all under x
LATER = {
    ("app/tauri", "app/"): "the window: the walk runs it for a change to its pages",
    ("app/tauri", "docs/guide"): "copied into the window, whose Docs the walk opens",
    ("app/tauri", "core"): "the texts of every source, for an error's own words",
    ("app/core", "app"): "the texts of every source, for an error's own words",
    ("app/core", "app/device/src/devkey.rs"): "one of those sources",
    ("app/core", "app/tauri/src"): "its commands.rs and lib.rs only, which are in TESTS_READ",
    ("app/core", "core"): "the texts of every source, for an error's own words",
    ("app/device", "app"): "every app crate's source, for its hooks",
    ("core/ci/executor", ".github/workflows"): "os.yml's engine job runs that test (changes.py, JOBS)",
    ("core/ci/executor", "os"): "os.yml's engine job runs that test (changes.py, JOBS)",
}


def outside():
    """{(unit, path)}: what the sources of each unit name outside its folder"""
    out = set()
    for d in NAMES:
        for at, folders, files in os.walk(os.path.join(units.ROOT, d)):
            at = os.path.relpath(at, units.ROOT)
            folders[:] = [x for x in folders if x not in ("target", "node_modules") and units.unit_of(f"{at}/{x}", NAMES) == d]
            for f in files:
                if not f.endswith(".rs"):
                    continue
                with open(os.path.join(units.ROOT, at, f)) as t:
                    text = t.read()
                found = {f"{at}/{p}" for p in re.findall(r'include_(?:str|bytes)!\(\s*"([^"]+)"', text)}
                if "CARGO_MANIFEST_DIR" in text:
                    # a folder above, and each name in the file that is under it
                    up = {f"{d}/{p or q}" for p, q in re.findall(r'"/?(\.\./[^"\s]*)"|\.join\("(\.\.)"\)', text)}
                    if re.search(r"CARGO_MANIFEST_DIR[^;]*\.parent\(\)", text):
                        up.add(f"{d}/..")
                    found |= up | {f"{u}/{n}" for u in up for n in re.findall(r'"([\w.-]+(?:/[\w.-]+)*)"', text)}
                for p in map(os.path.normpath, found):
                    if p != "." and not p.startswith("..") and not units.matches(p, d) and os.path.exists(os.path.join(units.ROOT, p)):
                        out.add((d, p))
    return out


class Read(unittest.TestCase):
    def test_a_change_to_what_a_unit_reads_starts_its_tests(self):
        found = outside()
        self.assertIn(("core/monty/docs", "docs/guide"), found)
        missing = []
        for d, p in sorted(found):
            if (d, p) in LATER or any(d == u and q.endswith("/") and units.matches(p, q) for u, q in LATER):
                continue
            # a folder's own name stands for the files read in it, named beside it
            inside = [q for u, q in found if u == d and q != p and units.matches(q, p)]
            file = p if os.path.isfile(os.path.join(units.ROOT, p)) else f"{p}/a.md"
            started = NAMES[d] in units.plan([file], NAMES, DEPS)["units"]
            counted = any(units.matches(p, r) for r in units.reads(d, DEPS))
            if not (started and counted) and not inside:
                missing.append(f"{d} reads {p}: a change there {'counts' if counted else 'does not count'} and {'starts' if started else 'does not start'} its tests")
        self.assertEqual(missing, [])

    def test_what_is_left_to_the_complete_run_is_still_read(self):
        found = outside()
        self.assertEqual([(d, p) for d, p in LATER if not any(d == u and units.matches(q, p) for u, q in found)], [])


if __name__ == "__main__":
    unittest.main()
