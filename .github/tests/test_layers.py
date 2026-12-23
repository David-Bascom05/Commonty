#!/usr/bin/env python3
# The wall between core and the apps (docs/design/layers.md,
# .github/layers.py): every workspace crate has a layer, and no dependency
# breaks the rule but those in STILL_WRONG.
# Run: python3 -B .github/tests/test_layers.py
import glob
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import layers  # noqa: E402
import units  # noqa: E402

# Wrong today. This list only gets shorter: a new wrong dependency is fixed,
# never added here. Delete a line in the change that takes the dependency away
STILL_WRONG = [
    # the storage box serves games and converts films itself
    ("core/storage/net", "core/games/core"),
    ("core/storage/net", "core/movies/convert"),
    # the private network knows who may join a game server
    ("core/network", "core/games/core"),
    # a box's computers know what a game server is
    ("core/compute/box", "core/games/core"),
    # the users service knows Git's numbering and visibility, and mail names
    ("core/accounts/worker", "core/git/core"),
    ("core/accounts/worker", "core/mail/core"),  # tests only
    ("core/accounts/keys", "core/photos/core"),  # tests only
    ("core/accounts/keys", "core/photos/store"),  # tests only
    # the app's own core builds on apps
    ("app/agent", "core/git/core"),
    ("app/core", "core/mail/core"),
    ("app/device", "core/git/remote"),
    ("app/device", "core/mail/box"),
    ("app/device", "core/mail/seal"),
    ("app/device", "core/photos/store"),
    # one app using another
    ("app/games", "app/computers"),
    ("app/photos", "app/movies"),
    ("app/photos", "core/movies/convert"),
    ("core/movies/store", "core/photos/core"),
    ("core/movies/store", "core/photos/store"),
]


class Layers(unittest.TestCase):
    def test_every_crate_has_one_layer(self):
        placed = [d for dirs in layers.LAYERS.values() for d in dirs]
        self.assertEqual(sorted(placed), sorted(set(placed)), "a crate is in two layers")
        _, deps = units.graph()
        self.assertEqual(sorted(set(deps) - set(placed)), [], "new crates: give each a layer in .github/layers.py")
        self.assertEqual(sorted(set(placed) - set(deps)), [], "no such crate: drop it from .github/layers.py")

    def test_no_crate_hides_outside_the_members(self):
        # cargo takes a path dependency as a member without it being listed
        _, deps = units.graph()
        found = {os.path.dirname(os.path.relpath(f, units.ROOT))
                 for top in ("core", "app", "os", "workers", "fleet", "tests")
                 for f in glob.glob(os.path.join(units.ROOT, top, "**", "Cargo.toml"), recursive=True)
                 if "target" not in f.split(os.sep) and "node_modules" not in f.split(os.sep)}
        self.assertEqual(sorted(found - set(deps)), [])

    def test_no_new_wrong_dependency(self):
        new = [f"{a} -> {b}" for a, b in layers.now() if (a, b) not in STILL_WRONG]
        self.assertEqual(new, [], "core must not depend on an app, nor an app on another (docs/design/layers.md)")

    def test_the_list_only_gets_shorter(self):
        now = set(layers.now())
        self.assertEqual([f"{a} -> {b}" for a, b in STILL_WRONG if (a, b) not in now], [],
                         "fixed: delete these from STILL_WRONG")


class Rule(unittest.TestCase):
    PLACED = {"store": layers.CORE, "device": layers.DEVICE, "mail": "mail", "mail-ui": "mail",
              "photos": "photos", "window": layers.SHELL, "fleet": layers.TESTS}

    def wrong(self, a, b, shipped=True):
        deps = {d: set() for d in self.PLACED}
        deps[a] = {b}
        out = {d: set(ds) if shipped else set() for d, ds in deps.items()}
        return layers.wrong(deps, out, self.PLACED) == [(a, b)]

    def test_nothing_below_depends_on_what_is_above(self):
        for a, b in [("store", "mail"), ("store", "device"), ("store", "window"), ("device", "mail"),
                     ("device", "window"), ("mail", "window")]:
            self.assertTrue(self.wrong(a, b), (a, b))
            self.assertTrue(self.wrong(a, b, shipped=False), (a, b, "tests count too"))
            self.assertFalse(self.wrong(b, a), (b, a))

    def test_apps_do_not_depend_on_each_other(self):
        self.assertTrue(self.wrong("mail", "photos"))
        self.assertTrue(self.wrong("photos", "mail"))
        self.assertFalse(self.wrong("mail-ui", "mail"))

    def test_a_test_fleet_is_for_tests(self):
        for a in ("store", "mail", "window"):
            self.assertTrue(self.wrong(a, "fleet"), a)
            self.assertFalse(self.wrong(a, "fleet", shipped=False), a)
        self.assertFalse(self.wrong("fleet", "mail"))


if __name__ == "__main__":
    unittest.main()
