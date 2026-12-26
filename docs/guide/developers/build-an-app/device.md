---
title: The device's tools
section: Build an app
order: 282
description: What the device gives an app, for saving, reading, working behind the screen and hearing of changes.
---

Everything an app needs is on one handle, `Device`, from the crate `commonty-app-device`. It is cheap to clone. [A small app, line by line](example-app.md) uses most of what is here.

## Save what a person types

`device.saves("notes")` keeps text. When it returns, the text is on this device's disk, encrypted. It goes to the boxes by itself, a few seconds after the last change.

| Call | When | Works while locked |
| --- | --- | --- |
| `save(name, bytes, stamp)` | After each pause in typing | Yes, once this device has been unlocked before |
| `save_now(name, bytes, stamp)` | The screen is left, or the app quits | Yes |
| `read(name)` | The text is opened | No |
| `remove(name, stamp)` | It was sent or thrown away | Yes |
| `waiting()` | You show what the boxes don't have yet | Yes, without the names |

- Names start with your app's name, as `notes/today`.
- One text is at most 1 MiB, and an app has at most 1,000 names and 64 MiB waiting.
- The **stamp** says which text yours was typed on. `save` answers with a new one: give that to the next `save`.
- If another window changed the text, `save` answers `Changed` and writes nothing. Read again.
- If another device changed it, both are kept. `read` gives the newest, and lists the `others`. `read_other` opens one.
- Keep the text in the field when a save is refused, and show the reason.

"Works while locked" is about these calls. The window refuses your screen's command once Commonty is locked, so save what is typed before that: at each pause, and when the screen is left.

## Read files

| Call | For |
| --- | --- |
| `get_file` | A whole file |
| `plans::read` | A part of a large one, such as a film |
| `with_client` | Everything else, such as the list of files |

A file that isn't on this device comes from a box, which can take 15 seconds, or fail.

## Change files

`with_client_mut` changes storage and is done when it returns. Every other app's change waits for it, so keep it short, and don't use it for typing. For a large file, use `with_client_mut_bg` behind the screen.

Make changes through `device.by("notes")`. Then the other apps are told, and yours isn't told of its own change.

## Work behind the screen

A **sitting** is the time from an unlock to a lock.

| Call | What it does |
| --- | --- |
| `device.this_sitting()` | The sitting now, or nothing while locked |
| `sitting.now()` | Whether it still lasts. Ask before each step of long work |
| `device.behind("notes", f)` | Runs `f` on a thread of its own. Doesn't start while locked |
| `sitting.memory(f)` | Your app's memory for this sitting, emptied by the lock |
| `sitting.kept(slot, read)` | A value read once and kept until you clear it |

## Hear of things

Register a `Service` for your app. Each call comes on a thread of its own, and you write only the ones you need:

| Call | When |
| --- | --- |
| `forget` | At every lock. End your work and drop what you hold elsewhere. You must write this one |
| `after_unlock` | After an unlock |
| `synced(device, services)` | Files of these apps changed, by another device or another app |
| `shared_changed` | Something in a shared space changed |

`device.tell_page("notes")` tells your screen to read again.

## Use another app's things

Apps don't use each other's code. They read each other's files:

- `device.saves("mail").read(name)` reads a draft of Mail's.
- A link is a screen and its parameters: the page calls `go("compose", { draft: id })` to open the draft `mail/drafts/<id>`.
- `synced` says when to read again.

Not every file is a text. A page of Pages, for one, is a chain of changes only Pages can read.

## Read more

The [design of the wall](https://github.com/David-Bascom05/Commonty/blob/main/docs/design/layers.md) says what each call promises and what it can wait for.
