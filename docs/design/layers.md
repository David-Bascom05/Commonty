# The wall between core and the apps

**What we want to defend against is bugs, so that an app can't break core.**
The wall is for the honest mistakes of our own apps: a lost only copy, a hang,
a full disk, a wrong name. It is no defence against an app that means harm, and
promises no secrecy between apps: it must stay easy to connect them. What comes
from outside (mail, files, web pages, other members, boxes) is never trusted,
in core or in an app.

For whoever builds an app and has never seen core.

## What a mistake costs

"Not covered yet" is a promise nobody has kept so far: do not lean on it. The
tests are in `app/device`: `src/device.rs` where nothing else is said.

| An app may | What core does | The test |
|---|---|---|
| panic in a hook | leaves it out; the device and the other apps go on | `a_service_that_panics_changes_nothing_for_the_device` |
| panic with the client or its memory in hand | takes the client back; the memory stays as it was | `the_client_comes_back_from_work_that_panics`; `memory_that_panics_holds_no_lock_up` (`tests/gate.rs`) |
| hang in a hook | waits 2 s with a person waiting, 10 s behind the window, then goes on without it | `a_service_that_never_returns_holds_nothing_up` |
| hang in `forget` | after 10 s ends the whole app, saves on the disk first, and says why at the next start | the same test, and `closed_for_a_lock_that_did_not_finish_nothing_is_lost_and_it_is_said` |
| hold a call open: a long change to storage | reads, saves and memory go on for every app | `reads_and_saves_wait_for_no_change_under_way` (`tests/gate.rs`) |
| the same, for the others' changes, a sync and the lock | they wait until it ends | not covered yet |
| hang in `behind` past a lock | asks it to forget once more when it ends; until then it runs on | not covered yet |
| loop on `save` | writes a name once a second, the newest text | `typing_writes_once_a_second_and_the_last_text_is_kept` (`src/saves.rs`) |
| loop until a hook's line is full | drops the oldest call, never the `forget` | `a_full_line_never_loses_what_the_lock_asked` |
| loop on `behind` | starts a thread each time | not covered yet |
| save far too much, or under a wrong name | refuses past 1 MiB a text, 64 MiB or 1,000 names an app, outside `<app>/`, and for a name no app has | `an_app_has_its_own_names_and_a_bound`, `removals_wait_within_the_bound_too` (`src/saves.rs`); `a_name_no_app_has_saves_nothing` (`tests/gate.rs`) |
| write far too much by `with_client_mut` | takes it | not covered yet |
| take another app's name | fails every test of the two; in a release leaves the second out | `services_are_called_once_each_in_the_order_registered` (`tests/contract.rs`) |
| forget to give something back | nothing to give back: the client and the memory are lent for one closure | by its form |
| keep something after a lock, in the device's memory | drops it at the lock, and lets nothing back in | `what_an_app_holds_is_dropped_by_the_lock_itself`, `the_lock_waits_until_it_is_dropped` (`src/sitting.rs`) |
| the same, in a `static` or a thread of its own | CI refuses it | `.github/tests/test_layers.py` |
| the same, in a copy it took out of the memory | nothing | not covered yet |
| stop the sending of everybody's saves (`hooks::stop`) | CI refuses it outside the window | `.github/tests/test_layers.py` |

## The wall

Core is what must not break: accounts and keys, storage, the transport,
updates, control and compute on the boxes, and the app's own device (its
key, sign-in, lock, sync and uploads). An app is what a person opens: Mail,
Photos, Movies, Pages, Git, Games, Computers, Passwords, Monty, and the Files
screen.

- **Whatever can hold the only copy of a person's data is core.** An app
  never does: it hands text to core, and says "saved" when core has it. The
  Files screen is an app; the Files drive's files not yet sent are core.
- Core never depends on an app, and one app never on another. What two of
  them need goes down, into core or a crate below both.
- So apps can change fast, and a mistake in one costs that app's screen, not
  the data and not the other apps. How far that is true today: the table
  above.

Each crate has a layer (`.github/layers.py`); it uses only layers below it,
or its own:

| Layer | What it is |
|---|---|
| rules | core's decisions without I/O, which `proofs/` proves |
| core | what boxes and Workers stand on |
| device | the app's own core: `app/device`, `app/core`, `app/keystore`, ... |
| an app, by its name | `app/mail` and `core/mail`; `app/photos` and `core/photos`; ... |
| shared | `app/shared`: what two or more apps use, and which knows none of them |
| shell | the window, `app/tauri`: it alone knows every app |

Test fleets stand outside: only tests use them. Git and its CI count as one
app, `git`, for now: as two, four dependencies between them would be wrong.

## The gate

What an app is given. All of it is in `app/device/src`, on one handle,
`Device`, which is cheap to clone. The aim: nothing an app calls while someone
is using it ever waits for anything but this device's own disk.

| Given | Core promises | The app must | Can it wait, and on what |
|---|---|---|---|
| `hooks::register(name, &service)` | each call comes on a thread of its own | register once, from `app/tauri/src/services.rs` | never |
| `Service::forget` | called at every lock, however it came | end what it runs and drop what it holds outside `memory` before returning | the lock waits for the app, 10 s at most |
| the other `Service` hooks: `keep_keys`, `after_unlock`, `synced`, `shared_changed`, ... | called only within a sitting where they give keys or content; `synced` also for what another app changed here; the defaults do nothing | not count on being waited for | the device waits for the app, 2 s or 10 s at most |
| `saves(app).save` (`saves.rs`) | on this device's disk, sealed, when it returns | see Saving | the disk, and up to 1 s after the last save of the same name |
| `save_now`, `remove` | the same | | the disk |
| `saves(app).read`, `waiting` | the newest text, sent or not | show `Text::others` | the disk; `read` of a text that is not on this device: the boxes, 15 s at most |
| `this_sitting`, `Sitting::now` | the time from an unlock to a lock; false from the first moment of a lock | ask `now` before each step of long work | never |
| `device.behind(app, f)` (`sitting.rs`) | a thread for this sitting; not begun while locked | start every thread this way | never |
| `sitting.memory(\|t: &mut T\| ..)` | emptied by the lock; nothing is put back after it | hold everything of a person's there, never in a `static` | only for the app's own other use of the same `T`: do no slow work inside |
| `with_client`, `read_copy` | storage as it was after the last change | expect "locked" while locked | never by itself; what is read inside may wait for the boxes |
| `get_file`, `view` | the same, one file's bytes | expect a file that is on no reachable box | the disk; for a file not on this device the boxes, 15 s at most |
| `plans::read` | a part of a large file, opened where it goes: no copy made, no lock held | ask for parts, not for a film | the disk, or the boxes |
| `with_client_mut`, `save_file` | a change to storage, on the disk when it returns | not use them for what a person typed: that is `saves` | **another app's change, until it ends**, and a sync for 5 s, then it says busy |
| `with_client_mut_bg` with `put_reader` | a large file taken in | call it behind the window only | a sync; and **every other change waits for it, for the whole of a film** |
| `sitting.kept(slot, read)` with a `Kept` in the memory | what `read` gave, until it is cleared or the lock; a clear while it reads is never undone by it | clear it when `synced` names the app it came from | as long as `read` |
| `device.tell_page(app)` | the page's `changed` called with that name, at most four times a second | call it when work behind is done, or `synced` told of another app's change; not each time the page asks | never |
| on the page, `changed(services)` | called when another device or a box changed something, with the names of the apps whose folder `<app>/` it is in, `files` or `home` | read again; it may come twice or late | never |
| a command of its own: `app/tauri/src/commands.rs` | only the app's window can call it | be `#[tauri::command(async)]`: a plain one runs on the window's own thread, and a save there stops the window; call `device.activity()`, check what it is given, return errors in words a person can read | |

What is in bold is not as it should be. `app/device/tests/gate.rs` measures each
call beside the same work done directly, with 1 and 8 apps, idle and during a
sync, and holds the bytes read, written and copied. `--nocapture` prints the
times. A small save copies nothing of the list of files, however many there are:
there is one list, in pieces (`core/storage/store/src/pieces.rs`), and a change
copies the few pieces on its way that a reader still holds. `tests/memory.rs`
holds the memory of each call at 100,000 files against that at 1,000.

An app that is a library of `core/`, used by boxes too, holds what it keeps
of a sitting in a `Held` (`core/held`), and empties it in its `forget`.

`saves` is new: Mail, Pages and the other apps still save in ways of their
own, and are being moved to it. A new app starts with it.

## Using it

A whole app: it saves what is typed, counts its words behind the window, shows
a draft of Mail's, forgets at the lock, and shows what the boxes do not have
yet. This is `app/device/src/example_app.rs`, which runs with the device's
tests; CI fails when the page shows anything else. Notes is not in the app
people have, and nothing real is under `notes/`.

```rust
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::saves::Stamp;
use commonty_app_device::sitting::{Kept, OfSitting, Sitting};
use serde_json::{json, Value};
use std::collections::BTreeSet;

const APP: &str = "notes";
const NOTE: &str = "notes/today";
const DRAFT: &str = "mail/drafts/1";

/// What Notes holds of a sitting: the device drops it at the lock
#[derive(Default)]
struct Shown {
    words: Kept<usize>,
    draft: Kept<Option<String>>,
}
impl OfSitting for Shown {
    const APP: &'static str = APP;
}

struct Notes;
impl Service for Notes {
    // nothing is held outside the device's memory
    fn forget(&self, _: &Device, _ended: u64) {}
    // Files of these apps changed, here by another app or on another device:
    // read again when next asked, and the screen told to ask
    fn synced(&self, device: &Device, services: &BTreeSet<&'static str>) {
        let Some(sitting) = device.this_sitting() else { return };
        if services.contains("mail") {
            sitting.memory(|s: &mut Shown| s.draft.clear());
            device.tell_page(APP);
        }
        if services.contains(APP) {
            count(&sitting);
        }
    }
}

/// Called by app/tauri/src/services.rs before the window starts
fn register() {
    hooks::register(APP, &Notes);
}

/// The note's words counted anew behind the window, and the screen told
fn count(sitting: &Sitting) {
    // None: locked meanwhile, and nothing is put back
    sitting.memory(|s: &mut Shown| s.words.clear());
    sitting.device().behind(APP, |sitting| {
        // the newest text, whichever of two counts is done last
        let words = || Ok(sitting.device().saves(APP).read(NOTE)?.map_or(0, |t| String::from_utf8_lossy(&t.bytes).split_whitespace().count()));
        match sitting.kept(|s: &mut Shown| &mut s.words, words) {
            Ok(_) => sitting.device().tell_page(APP),
            Err(e) => eprintln!("Notes: not counted: {e}"),
        }
    });
}

/// The page's `notes` command
fn notes(device: &Device, action: &Value) -> Result<Value, String> {
    let saves = device.saves(APP);
    match action["do"].as_str() {
        // the page keeps the stamp of the text it shows, and types on it
        Some("open") => Ok(match saves.read(NOTE)? {
            Some(t) => json!({ "text": String::from_utf8_lossy(&t.bytes), "stamp": t.stamp.to_string(), "others": t.others.len() }),
            None => json!({ "text": "", "stamp": null, "others": 0 }),
        }),
        // no question whether it is unlocked: what was typed as the lock came
        // is saved too. "Saved" is shown once this returns, an error as it is
        Some("type") => {
            let text = action["text"].as_str().ok_or("no text")?;
            let on = action["stamp"].as_str().map(str::parse::<Stamp>).transpose()?;
            let stamp = saves.save(NOTE, text.as_bytes(), on).map_err(|e| e.to_string())?;
            if let Some(sitting) = device.this_sitting() {
                count(&sitting);
            }
            Ok(json!({ "stamp": stamp.to_string() }))
        }
        Some("words") => {
            let sitting = device.this_sitting().ok_or("locked")?;
            Ok(json!(sitting.memory(|s: &mut Shown| s.words.get().copied()).ok_or("locked")?))
        }
        // another app's thing, asked for in that app's name, and where it opens
        Some("draft") => {
            let sitting = device.this_sitting().ok_or("locked")?;
            let read = || Ok(device.saves("mail").read(DRAFT)?.map(|t| String::from_utf8_lossy(&t.bytes).into_owned()));
            let text = sitting.kept(|s: &mut Shown| &mut s.draft, read)?;
            Ok(json!({ "text": text, "link": { "screen": "mail", "params": { "draft": DRAFT } } }))
        }
        // locked too, without the names then
        Some("waiting") => Ok(json!(saves.waiting().iter().map(|w| json!({ "name": w.name, "bytes": w.bytes })).collect::<Vec<_>>())),
        _ => Err("not one of Notes'".into()),
    }
}

#[test]
fn a_note_is_typed_locked_and_still_there() {
    let dir = tempfile::tempdir().unwrap();
    let device = commonty_app_device::testing::alone(dir.path());
    register();
    device.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
    let ask = |action: Value| notes(&device, &action);

    let first = ask(json!({ "do": "type", "text": "buy milk" })).unwrap();
    while ask(json!({ "do": "words" })).unwrap() != 2 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    device.lock(Why::Asked);
    assert!(ask(json!({ "do": "open" })).is_err() && ask(json!({ "do": "words" })).is_err());
    // the last keys, pressed as it locked
    ask(json!({ "do": "type", "text": "buy milk and bread", "stamp": first["stamp"] })).unwrap();
    // this device has no boxes: it waits, and the person can be told so
    assert_eq!(ask(json!({ "do": "waiting" })).unwrap(), json!([{ "name": null, "bytes": 18 }]));

    device.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
    assert_eq!(ask(json!({ "do": "words" })).unwrap(), Value::Null, "the last sitting's count is gone");
    assert_eq!(ask(json!({ "do": "open" })).unwrap()["text"], "buy milk and bread");
    assert_eq!(ask(json!({ "do": "waiting" })).unwrap()[0]["name"], NOTE);
    // typed on the older text: refused, and nothing is overwritten
    assert!(ask(json!({ "do": "type", "text": "buy tea", "stamp": first["stamp"] })).is_err());
    device.lock(Why::Asked);
}
```

On the page (`app/web/screens/<app>/`): call the command after each pause in
typing, keep the stamp it returns for the next call, and leave the text in
the field, with the error beside it, when the call fails. Call `save_now` when
the screen is left.

[example_screen.js](example_screen.js) is Notes' screen, with a test: what a
screen exports, one save after the other, and what was typed kept when the last
save is refused after the screen was left.

## Saving

An app saves through `device.saves("<app>")`, and keeps no journal, queue or
draft file of its own.

- **Which call.** Typed text: `save`, as often as the window likes. The screen
  is left, the app hides, locks or quits: `save_now`. Opened again: `read`. Sent
  or discarded: `remove`, with the stamp. Things that belong together are one
  name that holds them all: a crash can fall between two saves. What is only of
  this device (a path, a window's place) is not a save.
- **What is promised.** When it returns, the text is on this device's disk,
  sealed: a crash, a lock or a sync under way does not lose it. It is not on the
  boxes yet: the device sends it after 3 s without a newer one, or after a
  minute of typing.
- **While locked.** `save`, `save_now` and `remove` work, on a device unlocked
  once before; `read` does not. What was saved is sent after the next unlock.
- **Conflicts.** Each save says what it was typed on, by the stamp of the last
  save or read. Typed on another device meanwhile: both are kept, `read` gives
  the newest and lists the `others`, `read_other` opens one; `remove` only what
  the person lets go. Typed in another window of this device: `save` answers
  `Changed` and writes nothing; read again, never save over it.
- **What still waits.** `saves(app).waiting()`, or `device.saves_waiting()` for
  all: the app, when, how large, and the name while unlocked.
- **Refused.** A refused save wrote nothing and dropped nothing. The window
  keeps the text, shows the reason, and tries again at the next change.
- **Over 1 MiB:** not yet. A large file goes to storage itself (`put_reader`),
  which is refused while locked.

## Connecting apps

Apps connect through core, never by using each other's crates. `Notes` above
does all three with a draft of Mail's:

- **Read.** Every app can read every file of the account by its name:
  `device.saves("mail").read(name)` for a text, sent or not, `get_file` for
  another file, `with_client(|c| Ok(c.list()))` for the names (`path` in each;
  what still waits to be sent is not in it, but in `waiting`). How an app writes
  a file belongs to that app: put the type both read into a crate of `core/`.
  **Not everything is a file with a text in it:** a page of Pages is a chain of
  changes under `.commonty/pages/`, which only Pages' own crate reads, so no
  other app can show one yet.
- **Link.** Give the page a screen and its parameters; it calls
  `go(screen, params)` (`app/web/app.js`). An app turned off shows Home.
- **React.** `Service::synced(device, apps)` names the apps whose files
  changed, or were deleted: by a sync, or on this device. An app's files are
  those under `<app>/` and `.commonty/<app>/`. An app makes its
  changes through `device.by(app)` (`save_file`, `with_client_mut`,
  `with_client_lent`) or `saves(app)`, which say who it is: every app but that
  one is told, so Photos hears of its own folder when Files changes a photo and
  not after its own change. Called on the device itself, they tell everybody.
  It happens behind the call, at most four times a second, and the call waits
  for none of them. The page hears of a sync by itself, and of a change on this
  device when the app calls `device.tell_page(app)`.

One thing is awkward today: what parameters a screen takes is written nowhere.
The smallest call that would end it is `link(name)`, one function a screen
exports, saying which screen and parameters open a file.

## Shared by apps

What two or more apps use today is a shared part, and knows no app: it is
handed what it shows and may do. On the page, in `app/web`, each loads only what
stands below it, or its own:

| Folder | What it is | It may load |
|---|---|---|
| `shared/kit` | the small controls | nothing else of ours |
| `shared/<name>` | whole viewers and other parts | the kit, other shared parts |
| `screens/<app>` | an app | the shared parts, the kit, and what the window gives: `app.js`, `apps.js`, `space.js`, `screens/monty-w9.js` |
| the rest | the window | everything: it alone knows every app |

A shared part does not load `app.js` either: the app hands it the call.
[example_shared.js](example_shared.js) is a new app that shows a photo so, with
a test. What a part needs its app for (a call, a time written, a failure said)
is an argument, and `.github/units.py` names the apps that walk it. Rust
that apps share goes in `app/shared/<name>`, a crate below them all.

`.github/tests/test_layers.py` holds the page to this too. A file is loaded by
its name in the text, never by one worked out as it runs, which no check can
follow. What is still wrong is in `PAGE_STILL_WRONG`, and only gets shorter.

## Adding an app or a crate

1. The crate: `app/<name>` for the app on the device, `core/<name>/...` for
   rules or a box's part, in `members` in `Cargo.toml`. Notes' would be:

   ```toml
   [package]
   name = "commonty-app-notes"
   description = "The app's Notes"
   version = "0.1.0"
   edition.workspace = true
   license.workspace = true
   rust-version = "1.92"

   [dependencies]
   commonty-app-device = { path = "../device" }
   serde_json = "1"

   [dev-dependencies]
   commonty-app-core = { path = "../core" }
   commonty-app-device = { path = "../device", features = ["testing"] }
   tempfile = "3"
   ```

   `testing` has `alone` (a device with no boxes), `again` (the next start of
   the app), `typed_elsewhere` (another device's text) and `World` (devices with
   a users service).
2. Its layer: a crate in `app/<name>` is the app `<name>` by itself. A new
   folder of `core/` needs a line in `LAYERS` (`.github/layers.py`): the
   app's name for an app's, `CORE` only for what a box or the device cannot
   do without.
3. The window, all of these:

   | What | Where |
   |---|---|
   | the crate, and `register()` | `app/tauri/Cargo.toml`, `src/services.rs` |
   | the command | `app/tauri/src/commands.rs`, the handler in `src/lib.rs`, `capabilities/main.json` |
   | the command's name | `COMMANDS` in `app/core/src/commands.rs`, and in the same order `app/isolation/index.js`, without which each call fails |
   | what it answers while locked | `app/tauri/src/doortest.rs`: each action in `calls()`, and those a locked app may answer in `OPEN` (`save`, `save_now`, `remove`, `waiting`), with why |
   | the app's name | `APPS` and `BUILT` in `app/core/src/apps.rs` |
   | the screen | `app/web/screens/<app>/`; in `app/web`: `app.js` (its import, and `screens`), `apps.js` (name, icon), `index.html` (its sheet), `screens/home.css` (a tile colour of its own) |

4. CI. The walk opens every screen of the real window on made-up answers and
   looks at what is drawn; an app has a section of it:

   | What | Where |
   |---|---|
   | the steps, and the command's made-up answer | `app/tauri/src/walk_<app>.rs`, named in `walk.rs`: `SECTIONS`, `DESKTOP_SECTIONS`, `walk_apps`, `answer` |
   | which change walks it, and for how long | `.github/units.py`: `SECTIONS`, `WALKED`, `SCREENS`, `WALK_FILES`, `SECONDS` |
   | the crate's tests | `app/package.nix`; `.github/workflows/app.yml`, three times |

5. Then, and after each later change of a dependency or a `pub` item:
   `cargo check`, `nix run .#cargo-nix` and `python3 .github/api.py`. What they
   write is part of the change.

Then `python3 -B .github/tests/test_layers.py`, which takes a second. What it
says, and what to do:

| It fails with | Do |
|---|---|
| `a -> b (ships)`, "core uses no app, and no app another" | Move what both need into a crate below both, or let the shell hand it over. `(tests)`: move the test up, to the crate that may use both |
| `screens/a -> screens/b`, "no app loads another" | Move what both show into `app/web/shared`, and hand it what it needs |
| "say ... whether it is core or an app" | Add the line of step 2 |
| "start it with the device's `behind`" | A thread or task was started another way: use `behind` |
| "keep it in the device's memory" | A `static` that can hold something: use `Sitting::memory` |
| "fixed: delete these", "fewer now" | Good: delete the line from the list |

**Never add to the exceptions** (`STILL_WRONG`, `PAGE_STILL_WRONG`, `THREADS`, `KEEPS` in
`.github/tests/test_layers.py`). They are what was wrong when the wall was
drawn, and only get shorter. If nothing above fits, ask David.

## What the wall does not do today

Beside what the first table calls not covered:

- **One process.** Every app runs inside the window's process. One that crashes
  it (a stack overflow, a fault in a C library, memory used up) or keeps every
  core busy takes the others and the device with it.
- **The handle is not narrowed.** Any app can call all of `Device`, and read,
  change and delete any file of the account. That is meant: see Connecting apps.
- **The checks read source.** Threads and statics are found by how they are
  usually written: one started by a library, or a `thread_local!`, is not seen.
- **What is still wrong** would be listed, each with what ends it: 0 dependencies
  (`STILL_WRONG`); and the threads and statics in `THREADS` and `KEEPS` are, a
  few of which outlive a lock. Those two look at the apps' crates, the window,
  and the two crates of core that run ffmpeg and keep pictures in the window; a
  thread or a static in another crate of core is not seen.
