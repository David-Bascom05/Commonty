#!/usr/bin/env python3
"""A crate that opens a Records store puts two things in front of the person: the
changes that could not be put back by themselves, and the way back into a
store whose journal will not open (docs/design/records.md). The device does it
for every app that borrows the person's one store from it."""
import pathlib
import tomllib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
OPENS = ("Db::open(", "Home::open(", "Store::open(")
# each of them in one of its two forms: the app's own store, or one lent to all
CALLS = ((".unsent()", ".care()"), (".dismiss_unsent()",), ("Db::recover(", "Home::recover("))


def missing(source):
    """The calls the source of a crate that opens a store does not make."""
    if not any(call in source for call in OPENS):
        return []
    return [forms[0] for forms in CALLS if not any(call in source for call in forms)]


def stands_on_records(manifest):
    """Whether what the crate ships depends on the store; a test alone may."""
    parsed = tomllib.loads(manifest)
    tables = [parsed, *parsed.get("target", {}).values()]
    return any("commonty-records-store" in t.get("dependencies", {}) for t in tables)


def apps():
    """The folders of crates outside Records that depend on its store."""
    found = []
    for manifest in ROOT.glob("*/**/Cargo.toml"):
        where = manifest.parent.relative_to(ROOT)
        # the box server in core reads envelopes, and shows no one anything
        if where.parts[0] == "core" or "target" in where.parts:
            continue
        if stands_on_records(manifest.read_text()):
            found.append(manifest.parent)
    return found


class Apps(unittest.TestCase):
    def test_each_app_shows_what_waits_and_can_recover(self):
        for app in apps():
            source = "".join(p.read_text() for p in sorted(app.glob("src/**/*.rs")))
            self.assertEqual(missing(source), [], f"{app.relative_to(ROOT)}: see records.md, what an app must call")

    def test_a_test_alone_is_not_an_app(self):
        dep = 'commonty-records-store = { path = "../records/store" }'
        self.assertTrue(stands_on_records(f"[dependencies]\n{dep}\n"))
        self.assertFalse(stands_on_records(f"[dev-dependencies]\n{dep}\n"))

    def test_a_call_left_out_is_named(self):
        self.assertEqual(missing("Db::open(at); db.unsent(); db.dismiss_unsent()"), ["Db::recover("])
        self.assertEqual(missing("Home::open(at); home.care(); home.dismiss_unsent(); Home::recover(at)"), [])

    def test_an_app_that_borrows_the_store_needs_none(self):
        self.assertEqual(missing("device.records(APP)?.edit(&T, f)"), [])

    def test_the_device_opens_the_one_store(self):
        self.assertIn(ROOT / "app/device", apps())


if __name__ == "__main__":
    unittest.main()
