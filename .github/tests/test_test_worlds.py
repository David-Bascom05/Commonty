"""The test worlds stay with the tests: app/git's gitworld (a made-up
device, its boxes, and MemoryOrder, an order of Git's records no users
service signed) is compiled into the app, so only what a test mode runs
may name it: the walk (--walk), the agent test (--agent-test) and app/git's
end-to-end tests, and the box's own test of records that move (carry.rs). A member's app never reaches it.

python3 -m unittest discover -s .github/tests -p 'test_*.py'
"""
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent.parent
NAMES = re.compile(r"\bgitworld\b|\bMemoryOrder\b")
# where a test mode or a test runs; core/git/testing is a test crate of its own
ALLOWED = [re.compile(p) for p in (
    r"^app/git/src/gitworld\.rs$",
    r"^app/git/src/lib\.rs$",
    r"^app/git/src/e2e_[a-z_]+\.rs$",
    r"^app/tauri/src/walk[a-z_]*\.rs$",
    r"^app/tauri/src/agenttest\.rs$",
    r"^core/git/testing/",
    r"^core/git/box/tests/carry\.rs$",
)]


class TestWorlds(unittest.TestCase):
    def test_only_the_test_modes_name_them(self):
        found = []
        for top in ("app", "core", "os", "workers"):
            for f in (ROOT / top).rglob("*.rs"):
                rel = f.relative_to(ROOT).as_posix()
                if "/target/" in rel or any(a.search(rel) for a in ALLOWED):
                    continue
                if NAMES.search(f.read_text(errors="replace")):
                    found.append(rel)
        self.assertEqual(found, [], "a test world named outside the test modes")

    def test_lib_only_declares_it(self):
        lib = (ROOT / "app/git/src/lib.rs").read_text()
        uses = [l for l in lib.splitlines() if NAMES.search(l) and not l.lstrip().startswith("//")]
        self.assertEqual(uses, ["pub mod gitworld;"])


if __name__ == "__main__":
    unittest.main()
