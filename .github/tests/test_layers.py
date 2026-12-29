#!/usr/bin/env python3
# The wall between core and the apps (docs/design/layers.md, .github/layers.py):
# every crate has a layer, and no dependency breaks the rule but those in
# STILL_WRONG. Run: python3 -B .github/tests/test_layers.py
import glob
import os
import re
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import layers  # noqa: E402
import units  # noqa: E402

# Wrong today, and what takes each away. This list only gets shorter: never add
# to it, and delete a line with the change that ends its dependency
STILL_WRONG = {}


def said(edges):
    return [f"{a} -> {b} ({kind})" for a, b, kind in edges]


class Layers(unittest.TestCase):
    maxDiff = None

    def test_every_crate_has_a_layer(self):
        _, deps = units.graph()
        self.assertEqual([d for d in sorted(deps) if layers.layer(d) is None], [],
                         "say in .github/layers.py whether it is core or an app (docs/design/layers.md, Adding an app or a crate)")

    def test_no_crate_hides_outside_the_members(self):
        # cargo takes a path dependency as a member without its being listed
        _, deps = units.graph()
        found = {os.path.dirname(os.path.relpath(f, units.ROOT))
                 for top in ("core", "app", "os", "workers", "fleet", "tests")
                 for f in glob.glob(os.path.join(units.ROOT, top, "**", "Cargo.toml"), recursive=True)
                 if not {"target", "node_modules"} & set(f.split(os.sep))}
        # what fetch.sh fetched, on a machine that built the program below
        found = {f for f in found if not f.startswith("core/shapes/forgecad/")} - {"core/shapes/forgecad"}
        # the one program with a lock file of its own: it is made of ForgeCAD's
        # crates, fetched only by who builds it (docs/design/previews.md, STEP)
        found -= {"core/shapes/program"}
        self.assertEqual(sorted(found - set(deps)), [], "add it to the members in Cargo.toml (docs/design/layers.md)")

    def test_no_new_wrong_dependency(self):
        self.assertEqual(said(e for e in layers.now() if e not in STILL_WRONG), [],
                         "core uses no app, and no app another (docs/design/layers.md): move what is shared down")

    def test_the_list_only_gets_shorter(self):
        now = layers.now()
        self.assertEqual(said(e for e in STILL_WRONG if e not in now), [], "fixed: delete these from STILL_WRONG")


class Page(unittest.TestCase):
    PAGE = "docs/design/layers.md"

    def read(self, path):
        with open(os.path.join(units.ROOT, path), encoding="utf-8") as f:
            return f.read()

    def test_the_page_shows_the_example_that_runs(self):
        code = "app/device/src/example_app.rs"
        runs = self.read(code).split("// page: begin\n")[1].split("// page: end\n")[0]
        self.assertIn(f"```rust\n{runs}```\n", self.read(self.PAGE), f"{self.PAGE} shows another example than {code}: copy it there")

    def test_the_page_says_how_many_are_still_wrong(self):
        self.assertIn(f" {len(STILL_WRONG)} dependencies\n", self.read(self.PAGE), f"say the number in {self.PAGE}")


# Threads and tasks an app's crates, or the window, start other than by the
# device's `behind`: how many in each file, and whether one can still be at
# work on a person's things after a lock. This list may only get shorter
THREADS = {
    "app/tauri/src/copying.rs": (1, "yes: the 90 seconds after which a copied password leaves the clipboard; a lock that ended it would leave the password there"),
    # none of a person's things is in them, locked or not
    "app/computers/src/computers.rs": (1, "no: it waits for the terminal it opened to end, and reads away what that says"),
    "app/photos/src/map.rs": (1, "no: the weekly check of the public map files"),
    "app/tauri/src/background.rs": (2, "no: Lock and Quit in the tray"),
    "core/backup/src/running.rs": (1, "no: it reads which sectors of a disk were written, and ends with the backup"),
    "app/tauri/src/oslock.rs": (4, "no: they hear of the system's lock and sleep"),
    "core/passwords/src/api.rs": (1, "no: a timer, which only closes Passwords"),
    # the lock itself ends them
    "core/voice/portal/src/lib.rs": (2, "no: one waits for the desktop to say that the keyboard session is over, sees no text, and ends with the connection, which the closer ends; one sends a single key and waits for the desktop's answer, so that a lock need not wait for it (`within`), and ends with the answer or that connection"),
    "core/voice/run/src/worker.rs": (3, "no: one reads the engine process's answers and ends when that process does, one inside that process reads the requests and ends with it, one starts it when a recording begins and ends when it is up (a lock drops the recorder, and the worker's drop ends the process)"),
    "core/voice/run/src/lib.rs": (1, "no: it loads the clean-up model inside the engine's process and ends when it is in; the process is ended with the recorder"),
    "core/voice/run/src/live.rs": (1, "no: it writes a dictation down while it is spoken, and ends when the recording does (a lock drops the recorder, and a pass in flight is given up, zeroed and thrown away)"),
    "core/voice/typewin/src/selected.rs": (1, "no: whoever asks for the selected text, whether it can be written over, or whether the field is for a password, waits for its end, and it has a time limit"),
    "core/voice/portal/src/clipboard.rs": (1, "yes: what the person had on their clipboard before a text was pasted, handed out again until they copy something else; a lock that ended it would empty their clipboard"),
    "core/voice/typex/src/clipboard.rs": (1, "yes: what the person had on their clipboard before a text was pasted, handed out again until they copy something else; a lock that ended it would empty their clipboard"),
    "app/photos/src/photos_fit.rs": (1, "no: the lock waits until none of them draws (`close`)"),
    "app/tauri/src/agent.rs": (1, "it may finish, and what it read is dropped: the list is kept only in its sitting"),
    "core/storage/ffmpeg/src/sandbox.rs": (2, "no: they start ffmpeg and answer for its network, and see no film"),
    # told to stop, and a moment more: to be moved to `behind`
    "core/git/keys/src/server.rs": (1, "yes, a moment: an answer to a key being made when the lock drops the server"),
    "app/shared/cast/src/lib.rs": (1, "yes, a moment: a cast is told to stop, and ends at its next order"),
    "app/movies/src/movies_convert.rs": (3, "yes, a moment: the piece of a film being made when its ffmpeg is stopped"),
    "core/movies/convert/src/audio.rs": (1, "yes, a moment: the sound of a file being transcribed, until its ffmpeg is stopped"),
    "core/git/remote/src/gitcli.rs": (1, "yes, a moment: object names, given to a git its caller waits for"),
    "core/storage/ffmpeg/src/serve.rs": (2, "yes, a moment: the answer being sent when its session ends"),
    "core/storage/ffmpeg/src/still.rs": (1, "yes, a moment: one picture of a file being imported"),
    "core/storage/media/src/cache.rs": (1, "yes, a moment: what a read brought, until the disk has it, sealed"),
    # a queue kept whole on this device plays on after a lock (music.md, T19): decoded and sent to the speaker
    "app/music/src/music_cast_serve.rs": (2, "yes: the song to the one speaker cast to, until the cast ends, which every lock and `revoked` do"),
    "core/music/play/src/output.rs": (1, "no: samples, to the sound output"),
    "core/music/play/src/player.rs": (1, "yes: the queue kept whole, decoded; nothing outside it opens, its keys go when it plays out, is cleared, at `revoked` or a day after the lock. One let go of while a web server owes it an answer ends with that, within a minute: it has no key"),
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
    "app/files/src/mount.rs": (["HERE", "TURN"], "TURN no: a turn; HERE no: the folder's mount, and the numbers of the files read, for the system to forget them at the lock"),
    "app/dictation/src/lib.rs": (["DECODER", "FRONT", "LAYOUT"], "no: the app's own functions that decode a recording's sound, bring the window forward and read the keyboard's layout, handed over by the window"),
    "app/movies/src/movies.rs": (["OPENING"], "no: a turn, and nothing in it"),
    "app/photos/src/photos.rs": (["OPENING", "WRITERS"], "no: turns, and nothing in them"),
    "app/photos/src/photos_backup.rs": (["ONE"], "no: a turn, and nothing in it"),
    "app/photos/src/photos_albums.rs": (["ONE"], "no: a turn, and nothing in it"),
    "app/photos/src/photos_import.rs": (["ONE"], "no: a turn, and nothing in it"),
    "app/photos/src/photos_mend.rs": (["M"], "no: the device's own folder, while a pass runs"),
    "app/photos/src/map.rs": (["ALL", "W"], "no: the world map built into the app, and the towns it names"),
    "app/passwords/src/folders.rs": (["GONE", "READING"], "no: a turn, and how often this device's copy was removed"),
    "core/passwords/src/recent.rs": (["CHANGING"], "no: a turn, and nothing in it"),
    "app/passwords/src/passwords.rs": (["BIOMETRIC", "SERVER"], "Passwords' server, made once; what it holds goes in its `locked`"),
    "app/tauri/src/commands.rs": (["START"], "no: when the app started"),
    "app/tauri/src/monty.rs": (["LIVE"], "no: Monty's public pages"),
    "app/git/src/git.rs": (["ONE"], "no: a turn, and nothing in it"),
    "app/tauri/src/clipboard.rs": (["HELD", "HELD", "HELD"], "yes: on Linux the one copied password, which the app itself hands to whoever pastes, for 90 seconds; elsewhere a count"),
    "app/tauri/src/webprocess.rs": (["ENDS"], "no: when the page's own process ended, to load it again only so often"),
    "core/git/remote/src/device.rs": (["ONE"], "no: a turn, and nothing in it"),
    "core/git/remote/src/notify.rs": (["ONE"], "no: a turn, and nothing in it"),
    "app/tauri/src/oslock.rs": (["WINDOWS_ON_LOCK"], "no: what to call at the system's lock"),
    "app/projects/src/beside.rs": (["BESIDE"], "no: the app's own functions, which read the titles of pages, files and photos"),
    "app/music/src/music.rs": (["C", "OPEN", "OPENING", "P"],
                               "OPENING no: a turn; C: the cast, ended at a lock, and the speakers on the network; OPEN: the library, let go at a lock; "
                               "P yes: the player, with the queue kept whole on this device and its keys while it plays on after a lock (music.md, T19)"),
    "app/music/src/music_queue.rs": (["LAST"], "no: the version of Music's queue text this device last read or wrote, a number"),
    "app/music/src/music_server.rs": (["R"], "yes: the Subsonic server, which locked streams only the queue kept whole, to its own login, while the player's queue is alive (`Alive`)"),
    "core/git/remote/src/changes.rs": (["CHANGES"], "no: a count of changes, no name or content"),
    "core/git/remote/src/checks.rs": (["ASK", "PINS"], "no: the app's own functions and versions"),
    "core/git/remote/src/early.rs": (["GOING"], "no: the folders of repositories whose first copy is being made, each gone when that ends, which a lock does"),
    "core/git/remote/src/mirrors.rs": (["USE"], "no: a turn, and nothing in it"),
    "core/monty/w8/src/lib.rs": (["ALL"], "no: public data built into the app"),
    "core/movies/core/src/name.rs": (["R"], "no: patterns"),
    "core/voice/typewin/src/imp.rs": (["HOOKED"], "no: the chord's key code, a flag and a sender: Windows calls the hook with nothing of ours"),
    "core/voice/typex/src/clipboard.rs": (["ANSWERS", "BEFORE", "BEFORE_END"], "no: which connections to the X server answer other programs, and what Xlib did at an error before"),
    "core/voice/typex/src/lib.rs": (["LIB", "X"], "no: the system's X libraries, opened once and never closed, and the lock Xlib is used under"),
    "core/storage/ffmpeg/src/sandbox.rs": (["FAILED", "HANDED", "SPAWNER", "WORKS"], "no: addresses on this computer, for five seconds, and what starts ffmpeg"),
    "core/storage/ffmpeg/src/still.rs": (["A"], "no: whether this computer has an ffmpeg that works"),
    "core/photos/store/src/library.rs": (["POOL"], "no: threads"),
    # emptied by the app's own `forget`
    "app/computers/src/computers.rs": (["LIST", "GAMES"], "each a Held"),
    "app/computers/src/images.rs": (["BUILDS"], "a Held"),
    "app/games/src/games.rs": (["C", "G"], "C no: the catalogue; G: a Held inside"),
    "app/movies/src/movies_cast.rs": (["C", "P"], "the cast and the pairings"),
    "app/movies/src/movies_convert.rs": (["M"], "the numbers of the account's boxes"),
    "core/git/remote/src/order.rs": (["ORDER"], "the way to the users Worker"),
    "app/ai/src/lib.rs": (["AI", "ONE"], "ONE no: a turn; AI: the answers being written, saved as a lock ends them, and the endpoint"),
    "app/ai/src/local.rs": (["L"], "no: the engine's process, ended at a lock with the words in it, this computer's graphics card and the model being downloaded"),
    # what stays after a lock
    "core/git/remote/src/app.rs": (["LISTED", "LOCKS", "MIRRORED", "MOVED", "MOVED_TOLD", "PUSHES"],
                                   "yes: PUSHES and MOVED, the names of repositories pushed to; LOCKS, turns by a number made anew at each start; the others are emptied or hold no name"),
}
# the walk and the checks the app runs on itself, in folders of their own; an
# end-to-end test; and programs of their own
NOT_THE_APP = ("/e2e", "/walk", "test.rs", "/livecheck.rs", "/smoke.rs", "/src/bin/", "core/movies/convert/src/daemon.rs")


class Threads(unittest.TestCase):
    def test_an_app_starts_work_only_for_a_sitting(self):
        found = {f: n for f, n in layers.starts().items() if not any(x in f for x in NOT_THE_APP)}
        self.assertEqual({f: n for f, n in found.items() if n > THREADS.get(f, (0,))[0]}, {},
                         "start it with the device's `behind` (app/device/src/sitting.rs), so that a lock ends it: docs/design/layers.md, The gate")
        self.assertEqual({f: n for f, (n, _) in THREADS.items() if found.get(f, 0) < n}, {}, "fewer now: say so in THREADS")

    def test_an_app_keeps_nothing_past_the_device(self):
        # and what those tests are made with
        found = {f: n for f, n in layers.keeps().items() if not any(x in f for x in (*NOT_THE_APP, "/gitworld.rs", "/testexit.rs"))}
        named = {f: n for f, (n, _) in KEEPS.items()}
        new = {f: left for f, n in found.items() if (left := [x for x in n if x not in named.get(f, [])])}
        self.assertEqual(new, {}, "keep it in the device's memory (`Sitting::memory`, app/device/src/sitting.rs), so that a lock drops it: docs/design/layers.md, The gate")
        gone = {f: left for f, n in named.items() if (left := [x for x in n if x not in found.get(f, [])])}
        self.assertEqual(gone, {}, "fewer now: say so in KEEPS")

    def test_the_window_alone_ends_the_app(self):
        # an app that called these would stop the sending of everybody's saves
        shell_only = re.compile(r"\bhooks::(?:stop|on_unclean)\b|\bhooks::\{[^}]*\b(?:stop|on_unclean)\b")
        seen = layers.sources(lambda text: shell_only.findall(text))
        self.assertEqual(sorted(seen), ["app/tauri/src/testexit.rs"], f"only the window ends the app: {Page.PAGE}")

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
    PLACED = {"plan": layers.RULES, "store": layers.CORE, "viewer": layers.SHARED, "device": layers.DEVICE, "mail": "mail", "mail-ui": "mail",
              "photos": "photos", "window": layers.SHELL, "fleet": layers.TESTS}

    def wrong(self, a, b):
        """(refused in what ships, refused in tests)"""
        got = [layers.wrong(*deps, self.PLACED.get) for deps in [({a: {b}}, {}), ({}, {a: {b}})]]
        return got[0] == [(a, b, "ships")], got[1] == [(a, b, "tests")]

    def test_nothing_uses_what_is_above_it(self):
        up = ["plan", "store", "viewer", "device", "mail", "window"]
        for i, low in enumerate(up):
            for high in up[i + 1:]:
                self.assertEqual(self.wrong(low, high), (True, True), (low, high))
                self.assertEqual(self.wrong(high, low), (False, False), (high, low))

    def test_apps_do_not_use_each_other(self):
        self.assertEqual(self.wrong("mail", "photos"), (True, True))
        self.assertEqual(self.wrong("photos", "mail"), (True, True))
        self.assertEqual(self.wrong("mail-ui", "mail"), (False, False))

    def test_a_shared_viewer_is_below_the_apps_and_knows_none(self):
        # app -> shared -> core, never back: an app may use it, it may use core, it uses no app and not the device
        self.assertEqual(self.wrong("mail", "viewer"), (False, False))
        self.assertEqual(self.wrong("photos", "viewer"), (False, False))
        self.assertEqual(self.wrong("viewer", "store"), (False, False))
        self.assertEqual(self.wrong("viewer", "mail"), (True, True))
        self.assertEqual(self.wrong("viewer", "device"), (True, True))
        self.assertEqual(self.wrong("store", "viewer"), (True, True))

    def test_a_test_fleet_is_for_tests(self):
        for a in ("store", "mail", "window"):
            self.assertEqual(self.wrong(a, "fleet"), (True, False), a)
        self.assertEqual(self.wrong("fleet", "mail"), (False, False))

    def test_the_longest_folder_says_the_layer(self):
        self.assertEqual(layers.layer("core/storage/core"), layers.RULES)
        self.assertEqual(layers.layer("core/storage/net"), layers.CORE)
        self.assertEqual(layers.layer("core/git/testing"), layers.TESTS)
        self.assertEqual(layers.layer("app/music"), "music")
        self.assertEqual(layers.layer("app/shared/pdf"), layers.SHARED)
        self.assertIsNone(layers.layer("core/new"))
        self.assertIsNone(layers.layer("core/storages/x"))


if __name__ == "__main__":
    unittest.main()
