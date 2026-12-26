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
| Each call your screen makes, for the test that a locked window refuses it | `calls()` in `app/tauri/src/doortest.rs` |
| The app's name | `APPS` and `BUILT` in `app/core/src/apps.rs` |
| The names of the files it saves, so that Files doesn't show them as the person's own | `KEEPS` in `app/core/src/names.rs` |

Give the command `#[tauri::command(async)]`. Without `async` it runs on the window's own thread, and a slow answer freezes the window.

## 3. The screen

Put it in `app/web/screens/notes/`, and name it in these files of `app/web`:

- `app.js`: its import, and `screens`
- `apps.js`: its name, its icon and a line about it
- `index.html`: its style sheet
- `screens/home.css`: the colour of its tile

If it has settings, they are [a page of the app](screens.md#settings), named in `screens` too.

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

What they write is part of your change: `Cargo.lock`, `Cargo.nix`, and an `api.txt` beside each crate. `nix run` needs [Nix](https://nixos.org/download). On Linux, building the window needs more system libraries than the example did: they are `LINUX_DEPS` in `.github/workflows/app.yml`.

## 5. Send it

Open a pull request. If an AI agent works on it, `AGENTS.md` has the rules for agents. Say what a person can do now that they couldn't before, and what you tested.
