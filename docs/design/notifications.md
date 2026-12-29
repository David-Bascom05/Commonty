# Notifications

One way for every app to tell its person something outside its own screens, on
computers and phones: `app/shared/notify` (Rust), `app/device/src/notes.rs`,
`app/tauri/src/notes.rs`, `Phone.kt` on Android, and `app/web/shared/notify`
for the switches.

## How an app says something

In Rust, from any thread; it never waits:

```rust
use commonty_shared_notify::Note;

device.say(vec![Note {
    app: "git",                  // its name in the app list
    kind: "review",              // one of its own kinds, letters and digits
    id: pull_id,                 // the same thing said again takes the first one's place
    title: "Ann asked for your review".into(),
    text: "gate #14: Refuse expired tickets".into(),
    place: json!({ "path": "ann/gate/pulls/14" }), // what the page's go("git", …) is given
}]);
```

An app says what it has just learned from a change it took in, once. All that
one change brought goes in one call: more than three of an app become one, "12
new". What it has said before is the app's to remember; a note not shown, as
its app was looked at or turned off, is not said later.

What is answered elsewhere or taken back is taken off the screen by its ids:
`device.unsay("git", &[pull_id])`. Notes that became one stay.

In the app's own settings, its switches:

```js
import { noteSwitches } from "../../shared/notify/switches.js";
noteSwitches({ app: "git", kinds: [["review", "Reviews asked of you"]], settings: status.settings, set });
```

`set(name, value)` is the settings' own `set_setting`. A switch is this
device's, stored with its settings (`notes`): an app, `git`, or a kind,
`git:review`. One not named is on.

## When nothing is said

- The app is locked: it knows nothing new then. A locked phone goes on saying
  previews (feed.md).
- The app is turned off in Settings, or the app or the kind is off here.
- The window is in front and shows that app. Opening the app takes its shown
  notes away.

## What a lock screen shows

- Phones: which app, and "Something new". The words are private to the phone's
  own lock, and stay in its list after Commonty locks, as a preview's do.
- Computers: the computer's lock locks Commonty, and a lock takes every note
  away with its words, from the screen and from the system's list. Where
  Commonty cannot watch the computer's lock, a note has no words at all.
- What is handed to the system besides the words is a key with nothing in it.
  The place a press opens stays in the app's memory; a note from before a
  restart opens the app alone.

## Each system's own

| System | How | Not there |
|---|---|---|
| Linux | `org.freedesktop.Notifications` on the session's bus; markup in someone's words is shown as they wrote it | no such service: nothing is shown |
| Windows | toasts, under the name the installer gives the app | an app run without its installer may show none |
| Mac | the notification center, which asks the person at the first note | outside the app's bundle: nothing |
| Android | a channel for each app, so the phone's settings turn one off too | the person refused notifications |

Mail's "N new messages" and the previews of a locked phone stay as they are
(feed.md) until Mail says its own here.
