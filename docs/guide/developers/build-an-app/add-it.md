---
title: Add it to Commonty
section: Build an app
order: 286
description: Every file to change so that a new app is on Home, and the checks to run before you send it.
---

Say your app is `notes`. Ask before you build something large: open an issue that says what it is for.

## 1. The crate

Make `app/notes` with this `Cargo.toml`, and add it to `members` in the one at the top:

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

## 2. The window

| What | Where |
| --- | --- |
| The crate, and `register()` | `app/tauri/Cargo.toml`, `app/tauri/src/services.rs` |
| The command your screen calls | `app/tauri/src/commands.rs`, the handler in `app/tauri/src/lib.rs`, `app/tauri/capabilities/main.json` |
| The command's name, twice in the same order | `COMMANDS` in `app/core/src/commands.rs`, and `app/isolation/index.js` |
| What it answers while locked | `app/tauri/src/doortest.rs` |
| The app's name | `APPS` and `BUILT` in `app/core/src/apps.rs` |

Give the command `#[tauri::command(async)]`. Without `async` it runs on the window's own thread, and a slow answer freezes the window.

## 3. The screen

Put it in `app/web/screens/notes/`, and name it in these files of `app/web`:

- `app.js`: its import, and `screens`
- `apps.js`: its name and icon
- `index.html`: its style sheet
- `screens/home.css`: the colour of its tile

## 4. The checks

An automatic walk opens every screen of the real window on made-up answers. Give your app a part of it: `app/tauri/src/walk_notes.rs`, named in `walk.rs`. The [design of the wall](https://github.com/David-Bascom05/Commonty/blob/main/docs/design/layers.md) lists the few files of the checks that name each app.

Then run these from the top of the repository:

```text
cargo check
cargo test -p commonty-app-notes
python3 -B .github/tests/test_layers.py
nix run .#cargo-nix
python3 .github/api.py
```

The last two write files. Those are part of your change.

## 5. Send it

Read `AGENTS.md` first: it has the rules for every change, for people and programs alike. Then open a pull request. Say what a person can do now that they couldn't before, and what you tested.
