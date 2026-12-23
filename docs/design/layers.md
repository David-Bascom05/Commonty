# The wall between core and the apps

For whoever builds an app and has never seen core.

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
  the data and not the other apps. How far that is true today: the last
  section.

Each crate has a layer (`.github/layers.py`); it uses only layers below it,
or its own:

| Layer | What it is |
|---|---|
| rules | core's decisions without I/O, which `proofs/` proves |
| core | what boxes and Workers stand on |
| device | the app's own core: `app/device`, `app/core`, `app/keystore`, ... |
| an app, by its name | `app/mail` and `core/mail`; `app/photos` and `core/photos`; ... |
| shell | the window, `app/tauri`: it alone knows every app |

Test fleets stand outside: only tests use them.

## The gate

What an app is given. All of it is in `app/device/src`, on one handle,
`Device`, which is cheap to clone.

| Given | Core promises | The app must |
|---|---|---|
| `hooks::register(name, &service)` | each call comes on a thread of its own; an app that panics or hangs does not hold up the device or the other apps | register once, from `app/tauri/src/services.rs` |
| `Service::forget` | called at every lock, however it came | end what it runs and drop what it holds outside `memory` before returning; after 10 s (`LOCK_WAIT`) the whole app is ended |
| the other `Service` hooks: `keep_keys`, `after_unlock`, `after_sync`, `synced`, `shared_changed`, ... | called only within a sitting where they give keys or content; the defaults do nothing | not count on being waited for: 2 s with a person waiting, 10 s behind the window |
| `device.saves(app)`: `save`, `later`, `grow`, `update`, `record`, `read`, `names`, `remove`, `waiting` (`saves.rs`, `layers-saving.md`) | on this device's disk, sealed, when the call returns (`later` and `grow`: when the outcome is told), locked or not; never waits for a sync, a box or another app; sent to the boxes later; a text typed on another device at the same time is kept beside it, never overwritten | show "saved" only after `Ok`, and the error otherwise; pass the stamp of the text it was typed on; show `Text::others`; names start with `<app>/` or `.commonty/<app>/`, 32 MiB a text |
| `device.this_sitting()` | the time from an unlock to a lock; `Sitting::now` is false from the first moment of a lock | ask `now` before each step of long work |
| `device.behind(app, f)` (`sitting.rs`) | a thread for this sitting; not begun while locked | start every thread this way |
| `sitting.memory(\|t: &mut T\| ..)` | emptied by the lock; work begun before the lock puts nothing back after it | hold everything of a person's there, never in a `static`; do no slow work inside |
| `with_client`, `get_file`, `view` (`device.rs`) | storage as it was after the last change; never waits for a sync; "locked" while locked | expect a file that is on no reachable box: `get_file` gives up after 15 s |
| `with_client_mut`, `save_file` | a change to storage; waits at most 5 s for a sync, then says busy | not use them for what a person typed: that is `saves` |
| the feed: `synced`, `shared_changed`; on the page, `changed(services)` | called when another device or a box changed something | read again; it is a hint, and may come twice or late |
| a command of its own: `app/tauri/src/commands.rs` | only the app's window can call it | call `device.activity()`, check what it is given, return errors in words a person can read |

An app that is a library of `core/`, used by boxes too, holds what it keeps
of a sitting in a `Held` (`core/held`), and empties it in its `forget`.

`saves` is new: Mail, Pages and the other apps still save in ways of their
own, and are being moved to it. A new app starts with it.

## Using it

A whole app: it saves what is typed, counts its words behind the window,
forgets at the lock, and shows what the boxes do not have yet. This is
`app/device/src/example_app.rs`, which runs with the device's tests; CI
fails when the page shows anything else.

```rust
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::saves::Stamp;
use commonty_app_device::sitting::OfSitting;
use serde_json::{json, Value};

const APP: &str = "notes";
const NOTE: &str = "notes/today";

/// What Notes holds of a sitting: the device drops it at the lock
#[derive(Default)]
struct Counted {
    words: Option<usize>,
}
impl OfSitting for Counted {
    const APP: &'static str = APP;
}

struct Notes;
impl Service for Notes {
    // nothing is held outside the device's memory
    fn forget(&self, _: &Device, _ended: u64) {}
}

/// Called by app/tauri/src/services.rs before the window starts
fn register() {
    hooks::register(APP, &Notes);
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
            let text = action["text"].as_str().ok_or("no text")?.to_string();
            let on = action["stamp"].as_str().map(str::parse::<Stamp>).transpose()?;
            let stamp = saves.save(NOTE, text.as_bytes(), on).map_err(|e| e.to_string())?;
            device.behind(APP, move |sitting| {
                let words = text.split_whitespace().count();
                // None: locked meanwhile, and nothing is put back
                let _ = sitting.memory(|c: &mut Counted| c.words = Some(words));
            });
            Ok(json!({ "stamp": stamp.to_string() }))
        }
        Some("words") => {
            let sitting = device.this_sitting().ok_or("locked")?;
            Ok(json!(sitting.memory(|c: &mut Counted| c.words).ok_or("locked")?))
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
the field, with the error beside it, when the call fails. Call it at once when
the screen is left.

## Adding an app or a crate

1. The crate: `app/<name>` for the app on the device, `core/<name>/...` for
   rules or a box's part. Add it to `members` in `Cargo.toml`, then run
   `cargo check`, `nix run .#cargo-nix` and `python3 .github/api.py`.
2. Its layer: a crate in `app/<name>` is the app `<name>` by itself. A new
   folder of `core/` needs a line in `LAYERS` (`.github/layers.py`): the
   app's name for an app's, `CORE` only for what a box or the device cannot
   do without.
3. The window: `register()` in `app/tauri/src/services.rs`; the command in
   `app/tauri/src/commands.rs`, `lib.rs`, `capabilities/` and `COMMANDS`
   (`app/core/src/commands.rs`); the name in `app/core/src/apps.rs`; the
   screen in `app/web`.
4. CI: its walk in `WALKED` (`.github/units.py`), and its tests in
   `app/package.nix` and `.github/workflows/app.yml`.

Then `python3 -B .github/tests/test_layers.py`, which takes a second. What it
says, and what to do:

| It fails with | Do |
|---|---|
| `a -> b (ships)`, "core uses no app, and no app another" | Move what both need into a crate below both, or let the shell hand it over. `(tests)`: move the test up, to the crate that may use both |
| "say ... whether it is core or an app" | Add the line of step 2 |
| "start it with the device's `behind`" | A thread or task was started another way: use `behind` |
| "keep it in the device's memory" | A `static` that can hold something: use `Sitting::memory` |
| "fixed: delete these", "fewer now" | Good: delete the line from the list |

**Never add to the exceptions** (`STILL_WRONG`, `THREADS`, `KEEPS` in
`.github/tests/test_layers.py`). They are what was wrong when the wall was
drawn, and only get shorter. If nothing above fits, ask David.

## What the wall does not do today

The checks above read source and manifests. They stop mistakes, not an app
that means harm.

- **One process.** Every app runs inside the window's process, with all its
  rights. An app that crashes it (a stack overflow, a fault in a C library,
  memory used up) or keeps every core busy takes the others and the device
  with it. A panic does not, in a hook or in `behind`.
- **The handle is not narrowed.** Any app can call all of `Device`: read,
  change and delete any file of the account, and lock it. `saves` refuses
  names outside the folder it is asked for, but an app can ask for another
  app's.
- **The disk and the network are open.** An app can read and write the
  person's files and connect anywhere.
- **One page.** All screens are one web page: the script of one can change
  another's and call every app's command.
- **The checks can be passed by.** Threads and statics are found by how they
  are usually written: one started by a library, or a `thread_local!`, is
  not seen.
- **What is still wrong** would be listed, each with what ends it: 0 dependencies
  (`STILL_WRONG`); and the threads and statics in `THREADS` and `KEEPS` are, a
  few of which outlive a lock. Those two look at the apps' crates and the
  window only: a thread or a static in a crate of core is not seen, the
  cache of pictures and the running of ffmpeg among them.
