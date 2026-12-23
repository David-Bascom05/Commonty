#!/usr/bin/env python3
# The wall between core and the apps (docs/design/layers.md, .github/layers.py):
# every crate has a layer, and no dependency breaks the rule but those in
# STILL_WRONG. Run: python3 -B .github/tests/test_layers.py
import glob
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import layers  # noqa: E402
import units  # noqa: E402

# Wrong today, and what takes each away. This list only gets shorter: never add
# to it, and delete a line with the change that ends its dependency
STILL_WRONG = {
    # the boxes' and the Workers' programs
    ("core/storage/net", "core/games/core", "ships"):
        "access.rs, who may do what at a game server, moves down beside the guests",
    ("core/network", "core/games/core", "ships"):
        "the same access.rs",
    ("core/storage/net", "core/movies/convert", "ships"):
        "a film's order is read by the converter, not by the piece server",
    ("core/compute/box", "core/games/core", "ships"):
        "a game becomes a spec the box is handed, its catalogue and settings the app's",
    ("core/control/agent", "core/ci/client", "ships"):
        "the agent hands a CI job to the CI program, as it does a computer to compute",
    ("core/control/agent", "core/ci/workflow", "ships"):
        "with the CI program",
    ("core/control/worker", "core/ci/core", "ships"):
        "oidc's Facts and may_mint move to core/control/core",
    ("core/accounts/worker", "core/git/core", "ships"):
        "the visibility order and number_message move down (after #513)",
    # the app's own core
    ("app/agent", "core/git/core", "ships"):
        "name and oid_ok checks move down; Git's requests become Git's",
    ("app/core", "core/pages/core", "ships"):
        "pages.rs and pages_sync.rs move to app/pages (batch 4, #462)",
    ("app/core", "core/pages/engine", "ships"):
        "with them (batch 4, #462)",
    ("app/device", "core/git/remote", "ships"):
        "control.rs's CI jobs and shared.rs's repositories move to app/git",
    ("app/device", "core/ci/client", "ships"):
        "with control.rs's CI jobs",
    ("app/device", "core/ci/workflow", "ships"):
        "with control.rs's CI jobs",
    ("app/device", "core/mail/seal", "ships"):
        "keys::mail_public moves to core/accounts/keys",
    ("app/device", "core/mail/box", "ships"):
        "its testing feature's mail round moves to app/mail",
    ("app/device", "core/photos/store", "ships"):
        "plans.rs writes out the one type it uses, cache::Safe",
    ("app/device", "core/drive", "ships"):
        "default_budget and shows move to app/device (batch 4, #388)",
    # one app and another
    ("app/games", "app/computers", "ships"):
        "the pacing and the SSH key's text move down",
    ("app/photos", "core/movies/convert", "ships"):
        "a still from a film moves to a crate of its own, below both",
    ("core/movies/store", "core/photos/core", "ships"):
        "kept and fingerprint move down",
    ("core/movies/store", "core/photos/store", "ships"):
        "the picture cache and Blobs move down",
    ("core/git/remote", "core/ci/core", "ships"):
        "Git and its CI are one app, or CI tells Git through core",
    ("core/git/remote", "core/ci/workflow", "ships"):
        "the same",
    ("core/drive", "core/photos/core", "ships"):
        "the Photos folder is Photos' to give the drive (batch 4, #388)",
    ("core/monty/w5", "core/movies/core", "ships"):
        "Movies' tools move to core/movies, as Git's are (batch 4, #376)",
    ("core/monty/w5", "core/photos/core", "ships"):
        "Photos' tools move to core/photos (batch 4, #376)",
    # only tests
    ("app/core", "core/mail/core", "tests"):
        "the limit both keep is said once, below",
    ("app/core", "core/mail/seal", "tests"):
        "monty_marks.rs moves to app/mail (batch 4, #457)",
    ("app/git", "core/ci/workflow", "tests"):
        "as core/git/remote (batch 4, #458)",
    ("app/photos", "app/movies", "tests"):
        "the lock's test of both moves to app/tauri",
    ("core/accounts/keys", "core/drive", "tests"):
        "the drive's test moves to core/drive (batch 4, #388)",
    ("core/accounts/keys", "core/photos/core", "tests"):
        "the album test moves to core/photos",
    ("core/accounts/keys", "core/photos/store", "tests"):
        "with it",
    ("core/accounts/worker", "core/mail/core", "tests"):
        "the address test moves to core/accounts/mailtest",
    ("core/control/worker", "core/ci/workflow", "tests"):
        "the images test moves to core/ci",
    ("core/git/box", "core/ci/workflow", "tests"):
        "as core/git/remote",
    ("core/mail/seal", "core/monty", "tests"):
        "Mail's tools are tested in tests/monty (batch 4, #457)",
}


def said(edges):
    return [f"{a} -> {b} ({kind})" for a, b, kind in edges]


class Layers(unittest.TestCase):
    maxDiff = None

    def test_every_crate_has_a_layer(self):
        _, deps = units.graph()
        self.assertEqual([d for d in sorted(deps) if layers.layer(d) is None], [],
                         "say in .github/layers.py whether it is core or an app")

    def test_no_crate_hides_outside_the_members(self):
        # cargo takes a path dependency as a member without its being listed
        _, deps = units.graph()
        found = {os.path.dirname(os.path.relpath(f, units.ROOT))
                 for top in ("core", "app", "os", "workers", "fleet", "tests")
                 for f in glob.glob(os.path.join(units.ROOT, top, "**", "Cargo.toml"), recursive=True)
                 if not {"target", "node_modules"} & set(f.split(os.sep))}
        self.assertEqual(sorted(found - set(deps)), [])

    def test_no_new_wrong_dependency(self):
        self.assertEqual(said(e for e in layers.now() if e not in STILL_WRONG), [],
                         "core uses no app, and no app another (docs/design/layers.md): move what is shared down")

    def test_the_list_only_gets_shorter(self):
        now = layers.now()
        self.assertEqual(said(e for e in STILL_WRONG if e not in now), [], "fixed: delete these from STILL_WRONG")


class Rule(unittest.TestCase):
    PLACED = {"plan": layers.RULES, "store": layers.CORE, "device": layers.DEVICE, "mail": "mail", "mail-ui": "mail",
              "photos": "photos", "window": layers.SHELL, "fleet": layers.TESTS}

    def wrong(self, a, b):
        """(refused in what ships, refused in tests)"""
        got = [layers.wrong(*deps, self.PLACED.get) for deps in [({a: {b}}, {}), ({}, {a: {b}})]]
        return got[0] == [(a, b, "ships")], got[1] == [(a, b, "tests")]

    def test_nothing_uses_what_is_above_it(self):
        up = ["plan", "store", "device", "mail", "window"]
        for i, low in enumerate(up):
            for high in up[i + 1:]:
                self.assertEqual(self.wrong(low, high), (True, True), (low, high))
                self.assertEqual(self.wrong(high, low), (False, False), (high, low))

    def test_apps_do_not_use_each_other(self):
        self.assertEqual(self.wrong("mail", "photos"), (True, True))
        self.assertEqual(self.wrong("photos", "mail"), (True, True))
        self.assertEqual(self.wrong("mail-ui", "mail"), (False, False))

    def test_a_test_fleet_is_for_tests(self):
        for a in ("store", "mail", "window"):
            self.assertEqual(self.wrong(a, "fleet"), (True, False), a)
        self.assertEqual(self.wrong("fleet", "mail"), (False, False))

    def test_the_longest_folder_says_the_layer(self):
        self.assertEqual(layers.layer("core/storage/core"), layers.RULES)
        self.assertEqual(layers.layer("core/storage/net"), layers.CORE)
        self.assertEqual(layers.layer("core/git/testing"), layers.TESTS)
        self.assertEqual(layers.layer("app/music"), "music")
        self.assertIsNone(layers.layer("core/new"))
        self.assertIsNone(layers.layer("core/storages/x"))


if __name__ == "__main__":
    unittest.main()
