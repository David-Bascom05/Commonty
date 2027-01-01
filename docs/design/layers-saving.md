# Saving, for an app

The Saving section of [layers.md](layers.md).

Whatever can hold the only copy of a person's data is core, never an app. An
app saves through `Device::saves("<app>")` (`app/device/src/saves.rs`), and
keeps no journal, queue or draft file of its own. The examples there run as
tests: `cargo test -p commonty-app-device --doc`.

**Which call**

- A text: `save`. It waits for the disk (under a millisecond on an SSD), never
  for a sync, a box or another app.
- Typed text, or any thread that must not wait even for the disk: `later`. It
  returns the stamp at once, to type on, and tells the outcome when the text is
  on the disk. Texts typed while one is being written become one write.
- One file that several devices change (a list, marks, settings): `update`, and
  `record` to read it. The record's type says how two sides are joined
  (`Mergeable`); what another device changed meanwhile is joined in, nothing is
  refused. A change an app made by itself that still waits when another device
  removed the record goes with it. What the person changed, `change_on`, does
  not: it stands in storage beside the deletion, as one storage already had
  does. `outlived` lists such records, on any device; the app says `stands` for
  one that stays and deletes the others again. By what each device had seen,
  no clock.
- A whole file a screen writes or deletes: `write` and `delete`. At once in
  storage when it is free; while a sync has it, kept here. Either way that one
  version is replaced or deleted: what another device left beside it stays, for
  the app to read and join. Read it back with `kept`, also a copy by its listed
  name, list it with `overlay`. Not for a key, a counter, a grant or a record of who may do what.
- A log whose entries another device reads once: `grow`. An entry may be saved
  again until it is sent; after that the answer is `Sent`, and the text goes
  under the next name.
- Opened again: `read`. Which there are: `names`. Sent or discarded: `remove`,
  with the stamp.
- Things that belong together: one name that holds them all. Two names are two
  saves, and a crash can fall between them.
- A file a person adds, of any size: `add_file`, under a new name. It goes into
  storage when that is free. While a sync has it, the file is kept whole on this
  device's disk, sealed to the account (`app/device/src/held.rs`), and goes into
  storage behind the window. Read it with `range`, list it with `overlay`. It is on
  the disk twice while it goes; without room for that it waits for the sync, and
  `waits_for_room` is for the app to say so. Before others read it: `on_boxes`.
- Any other file over 32 MB goes to storage itself (`with_client_mut_bg` or
  `with_client_lent`, and `put_reader`), which is refused while locked and
  waits for a sync. Say "saved" only when that returns. The copy here stays until a box has the file, unless the disk is nearly
  full: after Forgot PIN, which makes the storage anew, it goes into that one.

Names begin with `<app>/`, or `.commonty/<app>/` for what Files does not show
(or are one file beside it, `.commonty/<app>-…`).
A save becomes a file of that name in the account's storage, so what is only of
this device (a path, a window's place) is not one.

**What is promised.** When `save` or `update` returns, or `later` tells, the text is on this device's disk,
sealed: a crash, a lock or a sync under way does not lose it. It is not on the
boxes yet: the device sends it after 3 seconds without a newer one, or after a
minute of typing (`grow`: 2 and 10 seconds). Give or take the few seconds between its looks.

**While locked.** `save`, `later`, `grow` and `remove` work, on a device unlocked
once before. `read`, `names`, `update` and `record` do not. What was saved is sent after the next unlock.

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

**Limits and refusals.** 32 MB a save; 256 MB and 100,000 names waiting for each
app. A refused save wrote nothing and dropped nothing. The window keeps the
text, shows the reason (`NotSaved` reads as one), and tries again at the next
change; it never says "saved" and never closes the text.

**The gate.** `python3 -B .github/tests/test_layers.py`, in every queue run. It
counts, in the crates that run in the app, the places that write a file or take
storage to write to, against the list `WRITES`. A new one fails: save through
`saves` instead. One fewer also fails until the list says so, so the list only
gets shorter. It reads the source's text, not what a crate does at run time,
and does not cover the programs that run on a box.
