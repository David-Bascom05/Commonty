# Saving, for an app

A section of `layers.md`, in a file of its own until that page takes it in.

Whatever can hold the only copy of a person's data is core, never an app. An
app saves through `Device::saves("<app>")` (`app/device/src/saves.rs`), and
keeps no journal, queue or draft file of its own. The examples there run as
tests: `cargo test -p commonty-app-device --doc`.

**Which call**

- Typed text: `save`, as often as the window likes. It writes a name at most
  once a second and may wait for that, so never call it on the window's thread.
- The screen is left, the app hides, locks or quits: `save_now`.
- Opened again: `read`. Sent or discarded: `remove`, with the stamp.
- Things that belong together: one name that holds them all. Two names are two
  saves, and a crash can fall between them.
- A file over 1 MB: not yet. It goes to storage itself (`with_client_mut_bg`
  and `put_reader`), which is refused while locked and waits for a sync.

Names begin with `<app>/`. A save becomes a file of that name in the account's
storage, so what is only of this device (a path, a window's place) is not one.

**What is promised.** When `save` returns, the text is on this device's disk,
sealed: a crash, a lock or a sync under way does not lose it. It is not on the
boxes yet: the device sends it after 3 seconds without a newer one, or after a
minute of typing.

**While locked.** `save`, `save_now` and `remove` work, on a device unlocked
once before. `read` does not. What was saved is sent after the next unlock.

**Conflicts.** Each save says what it was typed on, by the stamp of the last
save or read (none for a new name).

- Typed on another device meanwhile: both texts are kept. `read` gives the
  newest and lists the `others`; `read_other` opens one. Show them, and
  `remove` only what the person lets go.
- Typed in another window of this device: `save` answers `Changed` and writes
  nothing. Read again, or save under a new name; never save over it.

**What still waits.** `Saves::waiting` for the app, `Device::saves_waiting`
for all: the app, when, how large, and the name while unlocked. An entry goes
once the boxes have it. No screen shows this list yet.

**Limits and refusals.** 1 MB a save; 64 MB and 1,000 names waiting for each
app. A refused save wrote nothing and dropped nothing. The window keeps the
text, shows the reason (`NotSaved` reads as one), and tries again at the next
change; it never says "saved" and never closes the text.

**The gate.** `python3 -B .github/tests/test_layers.py`, in every queue run. It
counts, in the crates that run in the app, the places that write a file or take
storage to write to, against the list `WRITES`. A new one fails: save through
`saves` instead. One fewer also fails until the list says so, so the list only
gets shorter. It reads the source's text, not what a crate does at run time,
and does not cover the programs that run on a box.
