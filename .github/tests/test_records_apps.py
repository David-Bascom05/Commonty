#!/usr/bin/env python3
"""A crate that stands on Records puts two things in front of the person: the
changes that could not be put back by themselves, and the way back into a
store whose journal will not open (docs/design/records.md)."""
import pathlib
import tomllib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
CALLS = (".unsent()", ".dismiss_unsent()", "Db::recover(")


def missing(source):
    """The calls an app's source does not make."""
    return [call for call in CALLS if call not in source]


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
        self.assertEqual(missing("db.unsent(); db.dismiss_unsent()"), ["Db::recover("])


if __name__ == "__main__":
    unittest.main()
