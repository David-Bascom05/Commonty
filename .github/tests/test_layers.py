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
    "core/music/play/src/output.rs": (1, "yes: it holds the sound output, and tells the system's controls the title, artist and album of the song that plays, after a lock only of the queue kept whole; it ends with the player"),
    "core/music/play/src/player.rs": (1, "yes: the queue kept whole, decoded; nothing outside it opens, its keys go when it plays out, is cleared, at `revoked` or a day after the lock. One let go of while a web server owes it an answer ends with that, within a minute: it has no key"),
    # the device's own work, begun by the window
    "app/tauri/src/commands.rs": (5, "no: the unlock's own steps, and a sync, which has no client while locked"),
    "app/tauri/src/lib.rs": (9, "a phone's lock itself; a picture's answer may finish; the loops ask the device each round, and get nothing while locked"),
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
    "app/photos/src/photos_phone.rs": (["KEEPING"], "no: a turn, and nothing in it"),
    "app/photos/src/photos_backup.rs": (["KEEPING", "ONE"], "no: turns, and nothing in them"),
    "app/photos/src/photos_albums.rs": (["ONE"], "no: a turn, and nothing in it"),
    "app/photos/src/photos_import.rs": (["ONE"], "no: a turn, and nothing in it"),
    "app/photos/src/photos_mend.rs": (["M"], "no: the device's own folder, while a pass runs"),
    "app/photos/src/map.rs": (["ALL", "W"], "no: the world map built into the app, and the towns it names"),
    "core/passwords/src/recent.rs": (["CHANGING"], "no: a turn, and nothing in it"),
    "app/passwords/src/folders.rs": (["GONE", "READING"], "no: a turn, and how often this device's copy was removed"),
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


# Where an app's crates, or the window, write by themselves and not through
# the device's saves (app/device/src/saves.rs, docs/design/layers-saving.md):
# the places in each file that write a file, those that take storage to write
# to, and whether what is written can be the only copy then. Storage has what
# it took, but refuses while a sync has the client: then the only copy is what
# the window still holds. This list may only get shorter
WRITES = {
    # can be the only copy: to be moved, these first
    "app/tauri/src/monty.rs": (0, 1, "yes: what it is told to remember, until storage has it"),
    "app/pages/src/pages_boxes.rs": (3, 0, "no: a second copy of its journal and documents, to open from with no box; core's saves have the edits"),
    "app/pages/src/lib.rs": (0, 1, "no: which objects of a device that left still count, written down from what the boxes have"),
    "app/pages/src/shared.rs": (0, 3, "no: a shared page's words are in its journal and among what waits, sealed on this device's disk, until shared content has them"),
    "app/pages/src/shared_files.rs": (0, 3, "no: a shared page's file is on this device, or in one's own storage, until shared content has it"),
    "app/projects/src/together.rs": (0, 1, "no: a shared team's changes, saved with core's saves in one's own storage first; put for the others until they are there"),
    "app/projects/src/together/given.rs": (0, 3, "no: a project's copy for its guest, made from what is saved with core's saves, until it is there"),
    "app/projects/src/together/pictures.rs": (0, 2, "no: a picture for the others in a team, from the writer's own, which stays"),
    "app/pages/src/pages_columns.rs": (1, 0, "no: a test's, which writes what an older app is given"),
    "app/mail/src/mail.rs": (4, 1, "no: mail the boxes keep until it is in storage; the files: what the mail service was told and addresses heard again, a file the person saves, and a second copy of the members' mail keys seen"),
    "app/mail/src/drafts.rs": (3, 1, "yes: that Send was pressed on a draft, on this device alone, as another could send what was taken back here: on its disk as it is pressed, and with no answer from the mail service told if it cannot be; the text is in core's saves; the rest: no, which draft is open, which was being sent, and a mail or file put straight into storage when much waits already, which is told if it fails"),
    "app/mail/src/send.rs": (0, 1, "no: a copy in Sent let go, once storage has the one that names more people"),
    "app/mail/src/old.rs": (0, 1, "no: old mail is still in the person's file or the other mailbox until storage has it"),
    "app/mail/src/old_files.rs": (1, 0, "no: how far a picked file was read, on this device alone; without it the file is read from its beginning"),
    "app/mail/src/opened.rs": (3, 0, "no: sealed copies of opened mail the boxes have; two are a test's"),
    "app/git/src/ci.rs": (4, 1, "yes: a CI job's result, until storage has it; the rest: no, records the boxes have"),
    "app/git/src/keys.rs": (0, 2, "no: what a program asks with a key, which it holds until it is answered"),
    "app/git/src/local.rs": (0, 1, "no: nothing written, the device's key read"),
    "core/git/keys/src/api.rs": (2, 0, "no: what a program sends, until it is answered"),
    "core/git/keys/src/server.rs": (6, 0, "no: one fetch or push, until git is answered"),
    "core/git/remote/src/about.rs": (2, 0, "no: a repository's languages, counted from it"),
    "app/git/src/shared.rs": (0, 3, "no: git and the window keep what they push until it is answered"),
    "app/photos/src/photos.rs": (1, 9, "no: a photo saved where the person picked; an import's originals are at their source until the boxes have them; captions, albums and favourites are in core's saves"),
    "app/photos/src/photos_filing.rs": (0, 1, "no: which of a phone's uploads are in the library; without it they are looked at again"),
    "app/photos/src/photos_locked.rs": (2, 1, "no: a lock file, and how far a locked phone's backup is: its photos stay on the phone; which uploads were given up is told again"),
    "app/photos/src/photos_albums.rs": (0, 3, "no: a shared album points at its adder's own copy"),
    "app/movies/src/movies.rs": (1, 6, "yes: ratings and lists, when storage refuses; the file: no, TMDB's token, asked again"),
    "app/passwords/src/folders.rs": (2, 3, "no: the form holds what is typed until the folder has it, and its sealed draft (core/passwords/src/draft.rs) over a lock; the file: a copy of what was read"),
    "app/passwords/src/passwords.rs": (1, 4, "no: an attachment brought back from the storage's own history; an import, or a large attachment, is still at its source until storage has it, and files let go; the file: made from the keys"),
    "app/people/src/faces.rs": (0, 1, "no: `save_file` keeps it in the inbox while a sync has storage"),
    "app/people/src/kept.rs": (0, 1, "no: `save_file` keeps it in the inbox while a sync has storage"),
    "app/people/src/lib.rs": (1, 0, "no: the same record, through kept.rs"),
    "app/people/src/post.rs": (2, 0, "no: which links are open, given to the boxes from the person's own list"),
    "core/git/remote/src/notify.rs": (1, 0, "yes: which repositories are watched, on this device alone"),
    "core/git/remote/src/device.rs": (1, 0, "yes: the username, and the newest record seen of each repository"),
    "core/git/remote/src/repo.rs": (8, 0, "yes: a purge asked for and not finished, and that a delete is of both repositories of a name; the rest: no, records and packs the boxes have"),
    # not in core's saves: those go to every device, and only the one it was asked on is to sign it, once
    "core/git/remote/src/later.rs": (1, 0, "yes: a repository's new description, name or going public, until another device's record of it is here; twice on this disk before the person is told, whatever has the client"),
    "app/git/src/left.rs": (0, 2, "no: no text, but which records of a device that left count, a mark storage itself keeps; asked again until it has it"),
    "core/git/remote/src/dispatch.rs": (4, 0, "yes: a CI job not handed on yet; the allowance: no"),
    "core/git/remote/src/runs.rs": (6, 0, "yes: how far a CI run is, and the failures to tell of"),
    "core/git/remote/src/pulls.rs": (2, 0, "yes: which pull requests had their jobs run"),
    "app/movies/src/movies_cast.rs": (1, 0, "yes: the TVs paired here; paired again if lost"),
    "app/tauri/src/agent_kept.rs": (1, 0, "yes: the Allows remembered; asked again if lost"),
    "app/tauri/src/agent.rs": (1, 3, "no: the caller, a program on this computer, has the file and is told; the key is made again"),
    "app/computers/src/computers.rs": (2, 0, "no: the controller's list, and the terminal's script"),
    "app/music/src/music_server.rs": (2, 0, "yes: the login of the server on this computer; made again if lost"),
    # storage or a box has it, and it is asked for again
    "app/music/src/music.rs": (1, 2, "no: a song is still at its source until storage has it; the file: made from the keys; playlists, settings and marks are in core's saves"),
    "app/music/src/catalogue/keep.rs": (1, 0, "yes: recent searches and what was played from a catalogue, kept on this device alone; the rest: no, the catalogues' answers, asked again"),
    "app/music/src/music_family.rs": (0, 4, "no: a family's library in its shared space: a change is stored there, or refused and told; three only read"),
    "app/music/src/music_folders.rs": (1, 0, "yes: which folders of this computer are watched, and what was taken from them, of this device alone; picked again if lost, and no song goes with it"),
    "app/music/src/music_sound.rs": (1, 0, "yes: the crossfade and the equalizer, of this device's own speakers; set again if lost"),
    "app/music/src/music_lookup.rs": (1, 0, "no: which songs were looked up already"),
    "app/ai/src/lib.rs": (0, 2, "no: a chat deleted for good, and a message too large for a save, put into storage at once"),
    "app/ai/src/share.rs": (0, 4, "no: a copy of a chat put into a space when the person presses, refused and told when it does not get there; the chat stays"),
    "app/music/src/music_times.rs": (1, 0, "no: how long a press took to sound, a log of this device's"),
    "app/git/src/beside.rs": (0, 3, "no: git and the window keep what they push until it is answered"),
    "app/tauri/src/projects.rs": (1, 0, "no: a file saved where the person picked"),
    "app/games/src/games.rs": (1, 1, "no: the controller's list, and backups the game's box has"),
    "app/games/src/games_worlds.rs": (4, 0, "no: a backup on its way, a world packed from the file the person picked, also from another host's, and one saved where they picked"),
    "app/mail/src/lists.rs": (3, 0, "no: the last list read, and a repair's mark; mail held here is in storage"),
    "app/mail/src/fetchers.rs": (1, 0, "no: what the mail service was told"),
    "app/games/src/games_covers.rs": (2, 0, "no: pictures"),
    "core/storage/media/src/cache.rs": (4, 0, "yes: what Photos' backup and a cut-off import go on from, on this device alone; the pictures: no, made again"),
    "app/photos/src/map.rs": (2, 0, "no: public map files"),
    "app/photos/src/photos_mend.rs": (2, 0, "no: what a pass tried already"),
    "core/passwords/src/draft.rs": (2, 0, "yes: an entry being typed, sealed, on this device alone by design"),
    "core/passwords/src/icons.rs": (1, 0, "no: sites' icons"),
    "core/git/remote/src/app.rs": (8, 0, "no: lists, copies and archives made from the repositories, and which delete they are from"),
    "core/git/remote/src/stars.rs": (1, 0, "no: which stars still are to say whether the list shows"),
    "core/git/remote/src/whole.rs": (1, 0, "no: which packs are here, and which of them the index was made of"),
    "core/git/remote/src/front.rs": (1, 0, "no: which large packs were looked at already"),
    "core/git/remote/src/mirrors.rs": (1, 0, "no: when a copy was last used"),
    "core/git/remote/src/area.rs": (1, 0, "no: a file fetched and checked"),
    "core/git/remote/src/lfs.rs": (1, 0, "no: a file fetched"),
    "core/git/remote/src/packages.rs": (1, 0, "no: a file fetched"),
    "core/git/remote/src/ci.rs": (1, 0, "no: a log with its secrets taken out, on its way"),
    "core/git/remote/src/helper.rs": (1, 0, "no: which packs git took in"),
    "core/git/view/src/search.rs": (2, 0, "no: an index made from the repositories"),
    "app/tauri/src/commands.rs": (2, 1, "no: a PDF's copy, or a page's file, saved where the person picked; a translation: `save_file` keeps it in the inbox while a sync has storage"),
    "app/files/src/sheets.rs": (0, 1, "yes: what was typed in an open Excel file since it was last saved, if the app ends; saving gives it to storage, and the window asks before the file is left"),
    "app/dictation/src/known.rs": (1, 0, "no: a test's, a desktop file that is not the app's"),
    "app/dictation/src/lib.rs": (0, 1, "no: a transcript, made from its recording again"),
    "app/translate/src/lib.rs": (2, 0, "yes: the languages chosen, on this device alone; the mark of a download: no"),
    "app/translate/src/models.rs": (3, 0, "no: models, fetched again"),
    "app/translate/src/mic.rs": (1, 0, "no: the phone test's made-up model"),
    "core/voice/src/models.rs": (1, 0, "yes: which of two models hears, on this device alone; chosen again if lost"),
    "app/tauri/src/files_pictures.rs": (1, 0, "no: small pictures, sealed, made again"),
    "app/tauri/src/pdf.rs": (0, 11, "no: the open PDF has the changes, and says when they were not saved; the copies made beside it, also of several at once (watermarked, redacted, numbered, some pages, smaller, locked, a page as a picture), its attachments and an album: made from it, or from the pictures, again"),
    "app/tauri/src/backups.rs": (0, 9, "no: which folders and how often, refused and told when storage does not take it; a backup deleted or brought back is asked for by the person and answered; the rest reads"),
    "app/backup/src/again.rs": (1, 0, "yes: under which ids this computer was known; without it, its earlier backups stand as another computer's, and none is lost"),
    "app/backup/src/folders.rs": (2, 0, "no: files opened to be read"),
    "core/backup/src/bytes.rs": (1, 0, "no: a disk opened to be read"),
    "core/backup/src/check.rs": (3, 0, "no: a disk opened to be compared, and the kernel's cache let go"),
    "core/backup/src/container.rs": (3, 0, "no: a part of a disk opened as one of its own"),
    "core/backup/src/estimate.rs": (2, 0, "no: how far a backup is; without it, it reads the disk again"),
    "core/backup/src/files.rs": (7, 0, "no: files restored from a backup, which stays; what stood there steps aside, never written over"),
    "core/backup/src/running.rs": (5, 0, "no: the kernel's list of what a running disk writes"),
    "app/tauri/src/page_export.rs": (1, 0, "no: a page saved where the person picked"),
    "app/tauri/src/save.rs": (1, 0, "no: a file saved where the person picked"),
    "app/tauri/src/webdata.rs": (1, 0, "no: a lock file"),
    "app/tauri/src/headless.rs": (2, 0, "no: the walk's own folders"),
}


class Writes(unittest.TestCase):
    def test_an_app_saves_through_core(self):
        found = {f: n for f, n in layers.writes().items() if not any(x in f for x in (*NOT_THE_APP, "/tests.rs", "/kept_tests.rs", "/no_wait.rs", "/gitworld.rs", "/testexit.rs"))}
        named = {f: n[:2] for f, n in WRITES.items()}
        more = {f: n for f, n in found.items() if any(a > b for a, b in zip(n, named.get(f, (0, 0))))}
        self.assertEqual(more, {}, "save it with the device's `saves` (app/device/src/saves.rs, docs/design/layers-saving.md)")
        fewer = {f: found.get(f, (0, 0)) for f, n in named.items() if found.get(f, (0, 0)) != n and f not in more}
        self.assertEqual(fewer, {}, "fewer now: say so in WRITES")

    def test_every_way_to_write_is_seen(self):
        for line in ("std::fs::write(p, b)", "fs::rename(a, b)", "tokio::fs::copy(a, b)", "use std::fs::write;", "use std::fs::{read, write};",
                     "File::create(p)", "std::fs::File::options().append(true)", "std::fs::OpenOptions::new()", "tempfile::NamedTempFile::new()",
                     "commonty_storage::boxes::atomic_write(dir, name, b, None)", "kept::write_twice(p, b)", "kept::write(p, b)", "commonty_app_core::files::replace_file(to, f)"):
            self.assertEqual(len(layers.FILES.findall(line)), 1, line)
        for line in ("d.with_client_mut(|c| x)", "d.by(a).with_client_waiting(f)", "d.with_shared_waiting(ns, f)", "d.with_client_mut_bg(f)", "d.with_client_lent(f)", "d.with_client_away(f)", "d.with_shared(ns, true, f)",
                     "d.with_shared_device(ns, true, f)", "d.with_shared_client(ns, true, f)", "d.save_file(n, b)", "d.take_file(n, r)", "d.by(a).take_new_file(n, r)", "inbox::save_locked(d, n, b, t)"):
            self.assertEqual(len(layers.CLIENT.findall(line)), 1, line)
        for line in ("std::fs::read(p)", "File::open(p)", "d.with_client(|c| x)", "d.saves(\"mail\").save(n, b, on)", "std::fs::remove_file(p)"):
            self.assertEqual(layers.FILES.findall(line) + layers.CLIENT.findall(line), [], line)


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
