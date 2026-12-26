---
title: A small app, line by line
section: Build an app
order: 281
description: Notes, a whole app that saves what is typed, survives a lock and shows a draft from Mail.
---

Notes is a whole app in about a hundred lines. It isn't in the app people have. It is `app/device/src/example_app.rs`, and it runs with Commonty's own tests.

You need a copy of [Commonty's repository](https://github.com/David-Bascom05/Commonty) and Rust.

## 1. What it uses

Notes keeps one text under its own name, and shows a draft that belongs to Mail.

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
```

## 2. What it holds while the app is unlocked

The number of words and Mail's draft are read once and kept. They are in the sitting's memory, so the lock empties them, and Notes has nothing to clean up.

```rust
/// What Notes holds of a sitting: the device drops it at the lock
#[derive(Default)]
struct Shown {
    words: Kept<usize>,
    draft: Kept<Option<String>>,
}
impl OfSitting for Shown {
    const APP: &'static str = APP;
}
```

## 3. What it is told

`forget` runs at every lock. Notes holds nothing elsewhere, so it is empty. `synced` runs when files changed, by another device or another app: Notes forgets what it read, and tells its screen to ask again.

```rust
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
```

## 4. Work behind the screen

`behind` starts a thread that belongs to this sitting. If the app locks meanwhile, `kept` puts nothing back.

```rust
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
```

## 5. What it answers the screen

The screen sends one small object, and `do` says what it wants. Look at `type`: it doesn't ask whether the app is unlocked. What was typed as the lock came is saved too.

```rust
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
```

## 6. Try it

This test types a note, locks in the middle, and finds everything again. `alone` is a made-up device without boxes, so you need no account and no network.

```rust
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

Run it from the top of the repository:

```text
cargo test -p commonty-app-device --lib example_app
```

On Linux it needs a few system libraries first. On Ubuntu: `sudo apt install libtss2-dev libdbus-1-dev libudev-dev libssl-dev pkg-config`.

## 7. Its screen

The screen saves 400 milliseconds after the last key, one save after the other, each with the stamp the last one gave. This is the heart of it:

```js
// One save after the other, each typed on the stamp the last one gave
function save(o) {
  clearTimeout(o.timer);
  o.last = o.last.then(async () => {
    if (!o.typed) return;
    o.typed = false;
    try {
      o.stamp = (await ask({ do: "type", text: o.field.value, stamp: o.stamp })).stamp;
      refused = null;
      o.said.textContent = o.typed ? "Saving…" : "Saved";
    } catch (e) {
      // the text stays in the field, and here if the screen was left
      o.typed = true;
      refused = { text: o.field.value, stamp: o.stamp };
      o.said.textContent = `Not saved: ${e?.message ?? e}`;
    }
  });
  return o.last;
}
```

When a save is refused the text stays in the field, with the reason beside it. The whole screen is [example_screen.js](https://github.com/David-Bascom05/Commonty/blob/main/docs/design/example_screen.js).

## Next

- [The device's tools](device.md), for everything you can call
- [Add it to Commonty](add-it.md), to see an app of your own in the window
