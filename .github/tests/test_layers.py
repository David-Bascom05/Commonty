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


# Threads and tasks an app's crates, or the window, start other than by the
# device's `behind`: how many in each file, and whether one can still be at
# work on a person's things after a lock. This list may only get shorter
THREADS = {
    # none of a person's things is in them, locked or not
    "app/computers/src/computers.rs": (1, "no: it waits for the terminal it opened to end, and reads away what that says"),
    "app/photos/src/map.rs": (1, "no: the weekly check of the public map files"),
    "app/tauri/src/background.rs": (2, "no: Lock and Quit in the tray"),
    "app/tauri/src/oslock.rs": (2, "no: they hear of the system's lock"),
    "core/passwords/src/api.rs": (1, "no: a timer, which only closes Passwords"),
    "core/movies/convert/src/sandbox.rs": (2, "no: they start ffmpeg and answer for its network, and see no film"),
    # the lock itself ends them
    "app/photos/src/photos_fit.rs": (1, "no: the lock waits until none of them draws (`close`)"),
    "app/tauri/src/agent.rs": (1, "it may finish, and what it read is dropped: the list is kept only in its sitting"),
    # told to stop, and a moment more: to be moved to `behind`
    "app/music/src/music_cast_serve.rs": (2, "yes, a moment: the accept loop ends when the lock stops the cast (`Cast::lock`), and the answer being sent ends with its connection"),
    "core/music/play/src/output.rs": (1, "the sound output: it plays on after a lock only a queue kept whole on this device, which holds one key per file; any other queue is dropped first"),
    "core/music/play/src/player.rs": (1, "the decoder of the track playing, ended with the queue: the lock drops any queue not kept whole (`lock_out`)"),
    "app/movies/src/movies_cast.rs": (1, "yes, a moment: a cast is told to stop, and ends at its next order"),
    "app/movies/src/movies_convert.rs": (3, "yes, a moment: the piece of a film being made when its ffmpeg is stopped"),
    "core/movies/convert/src/serve.rs": (2, "yes, a moment: the answer being sent when its session ends"),
    "core/movies/convert/src/still.rs": (1, "yes, a moment: one picture of a file being imported"),
    "core/git/remote/src/gitcli.rs": (1, "yes, a moment: object names, given to a git its caller waits for"),
    # the device's own work, begun by the window
    "app/tauri/src/commands.rs": (5, "no: the unlock's own steps, and a sync, which has no client while locked"),
    "app/tauri/src/lib.rs": (8, "a picture's answer may finish; the loops ask the device each round, and get nothing while locked"),
}
# Statics that can hold something, of an app's crates and the window's. What an
# app holds of a sitting is in the device's memory (app/device/src/sitting.rs),
# which the lock empties; what is here the device cannot see. This list may
# only get shorter
KEEPS = {
    # none of a person's things is in them
    "app/movies/src/movies.rs": (["OPENING"], "no: a turn, and nothing in it"),
    "app/photos/src/photos.rs": (["OPENING", "WRITERS"], "no: turns, and nothing in them"),
    "app/photos/src/photos_backup.rs": (["ONE"], "no: a turn, and nothing in it"),
    "app/photos/src/photos_albums.rs": (["ONE"], "no: a turn, and nothing in it"),
    "app/photos/src/photos_import.rs": (["ONE"], "no: a turn, and nothing in it"),
    "app/photos/src/photos_mend.rs": (["M"], "no: the device's own folder, while a pass runs"),
    "app/photos/src/map.rs": (["W"], "no: the world map built into the app"),
    "app/passwords/src/passwords.rs": (["BIOMETRIC", "SERVER"], "Passwords' server, made once; what it holds goes in its `locked`"),
    "app/tauri/src/commands.rs": (["START"], "no: when the app started"),
    "app/tauri/src/monty.rs": (["LIVE"], "no: Monty's public pages"),
    "app/tauri/src/oslock.rs": (["WINDOWS_ON_LOCK"], "no: what to call at the system's lock"),
    "core/git/remote/src/checks.rs": (["ASK", "PINS"], "no: the app's own functions and versions"),
    "core/git/remote/src/mirrors.rs": (["USE"], "no: a turn, and nothing in it"),
    "core/monty/w8/src/lib.rs": (["ALL"], "no: public data built into the app"),
    "core/movies/convert/src/sandbox.rs": (["FAILED", "HANDED", "SPAWNER", "WORKS"], "no: addresses on this computer, for five seconds, and what starts ffmpeg"),
    "core/movies/convert/src/still.rs": (["A"], "no: whether this computer has an ffmpeg that works"),
    "core/movies/core/src/name.rs": (["R"], "no: patterns"),
    "core/photos/store/src/library.rs": (["POOL"], "no: threads"),
    # emptied by the app's own `forget`
    "app/music/src/music.rs": (["C", "I", "OPEN", "OPENING", "P"], "OPEN, I: emptied by `forget`; C: the cast, stopped by it; P: the player, which plays on only a queue kept whole; OPENING: a turn"),
    "app/music/src/music_lookup.rs": (["L"], "emptied by `forget`"),
    "app/music/src/music_podcast.rs": (["P", "S"], "emptied by `forget`"),
    "app/music/src/music_radio.rs": (["F"], "emptied by `forget`: the stations of the last search"),
    "app/music/src/music_server.rs": (["R"], "the server a person turned on: it keeps running locked, its library let go (`locked`), and holds no key"),
    "app/computers/src/computers.rs": (["LIST"], "a Held"),
    "app/computers/src/images.rs": (["BUILDS"], "a Held"),
    "app/games/src/games.rs": (["C", "G"], "C no: the catalogue; G: a Held inside"),
    "app/movies/src/movies_cast.rs": (["C", "P"], "the cast and the pairings"),
    "app/movies/src/movies_convert.rs": (["M"], "the numbers of the account's boxes"),
    "core/git/remote/src/order.rs": (["ORDER"], "emptied by the device"),
    # what stays after a lock
    "core/git/remote/src/app.rs": (["LISTED", "MIRRORED", "MOVED", "MOVED_TOLD", "PUSHES"],
                                   "yes: PUSHES and MOVED, the names of repositories pushed to; the others are emptied or hold no name"),
}
# the walk and the checks the app runs on itself, in folders of their own; an
# end-to-end test; and programs of their own
NOT_THE_APP = ("/e2e", "/walk", "test.rs", "/livecheck.rs", "/smoke.rs", "/src/bin/", "core/movies/convert/src/daemon.rs")


class Threads(unittest.TestCase):
    def test_an_app_starts_work_only_for_a_sitting(self):
        found = {f: n for f, n in layers.starts().items() if not any(x in f for x in NOT_THE_APP)}
        self.assertEqual({f: n for f, n in found.items() if n > THREADS.get(f, (0,))[0]}, {},
                         "start it with the device's `behind` (app/device/src/sitting.rs), so that a lock ends it")
        self.assertEqual({f: n for f, (n, _) in THREADS.items() if found.get(f, 0) < n}, {}, "fewer now: say so in THREADS")

    def test_an_app_keeps_nothing_past_the_device(self):
        # and what those tests are made with
        found = {f: n for f, n in layers.keeps().items() if not any(x in f for x in (*NOT_THE_APP, "/gitworld.rs", "/testexit.rs"))}
        named = {f: n for f, (n, _) in KEEPS.items()}
        new = {f: left for f, n in found.items() if (left := [x for x in n if x not in named.get(f, [])])}
        self.assertEqual(new, {}, "keep it in the device's memory (`Sitting::memory`, app/device/src/sitting.rs), so that a lock drops it")
        gone = {f: left for f, n in named.items() if (left := [x for x in n if x not in found.get(f, [])])}
        self.assertEqual(gone, {}, "fewer now: say so in KEEPS")

    def test_every_static_that_holds_something_is_seen(self):
        for line in ("static A: Mutex<u8> = x;", "    static M: std::sync::OnceLock<HashMap<u8, u8>> = x;", "pub(crate) static mut B: RefCell<u8> = x;",
                     "static A: (Mutex<Vec<u8>>, Condvar) = x;", "static A: Held<u8> = x;"):
            self.assertEqual(len(layers.statics(line)), 1, line)
        for line in ("static N: AtomicU64 = x;", "static W: &[u8] = x;", "fn f() -> &'static Mutex<u8> {", "fn f() -> &'static std::sync::Mutex<u8> {", "// static A: Mutex<u8> = x;"):
            self.assertEqual(layers.statics(line), [], line)

    def test_every_way_to_start_one_is_seen(self):
        for line in ("std::thread::spawn(|| x)", "thread::spawn(f)", "std::thread::Builder::new().spawn(f)", "tokio::spawn(f)",
                     "tauri::async_runtime::spawn(f)", "tauri::async_runtime::spawn_blocking(f)", "rt.spawn(f)", "use std::thread::spawn;",
                     "use std::thread::{sleep, spawn};"):
            self.assertEqual(len(layers.STARTS.findall(layers.shipped(line))), 1, line)
        for line in ("// thread::spawn(f)", "cmd.spawn()", "std::thread::scope(|s| s.spawn(f))", "device.behind(\"games\", f)", "std::thread::sleep(d)"):
            self.assertEqual(layers.STARTS.findall(layers.shipped(line)), [], line)

    def test_tests_are_not_the_app(self):
        text = "fn a() { thread::spawn(f) }\n#[cfg(test)]\nmod tests {\n    fn b() { thread::spawn(f) }\n}\nfn c() { thread::spawn(f) }\n"
        self.assertEqual(len(layers.STARTS.findall(layers.shipped(text))), 2)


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
