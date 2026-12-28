# What core keeps, and what apps keep

**In half a minute.** Whatever can hold the only copy of a person's data is
core. An app shows data and decides what it means. Core gives four places, and
every app uses these and no fifth: **files** (photos, films, mail, world
backups), **saves** (what is typed or done, kept on this device until the boxes
have it), **records** (small facts many devices change: read, favourite,
place in a film), and the **Files drive**. Today eight apps have written their
own merge or change log. Records replaces about 2,000 lines of app code, once
it is ready; until then an app that merges uses storage's three-way merge. Page
text, Git and the calculations of each app stay where they are.

Written 2026-12-23. Line counts leave out tests, comments and empty lines; what
would go is an estimate from reading.

## The rule, in use

| Place | For | An app may count on |
|---|---|---|
| files (`core/storage`) | anything large, or made once | on this device's disk when the call returns, sent by itself |
| saves (`app/device/src/saves.rs`) | text being typed, anything done while locked | the same, locked or not; listed as waiting until the boxes have it |
| records (`core/records`) | many small facts, changed on several devices | two devices' changes to different fields are both kept |
| drive (`core/drive`) | the folder on the computer | a closed or synced file is kept like any other |

A file kept on the device outside these (a cache, a counter) is read and
written with `commonty_storage::kept`: no file is nothing, any other failure is
an error, and what cannot be read is never written over.
`.github/unread.py` counts the places that do not do so yet; the count only
falls.

What deletes for good is on a list, `.github/tests/test_deletes.py`, each
function with why it may; one that starts by itself, with what it must know
first.

### Marks

A signed record proves who made it, not that it is the newest. So whoever takes
such records keeps, for each thing, the highest number seen (its mark): the
count of a server's placement, the version of an invite list, the length of
the users log, the roots an account moved on from.

1. A mark only rises. It stays when its record goes, and is written down before
   the record is.
2. Two states are joined (the disk's with the running one, a copy with its
   twin) by the higher mark of each thing, first; then every record, from
   wherever it comes, is judged by the joined marks. What is held already and
   lies below them goes.
3. While a mark cannot be read, what depends on it is refused or asked for
   again, and that is said; it is never taken for a first look. There is always
   a way on that the person or the log can take.

The deciding part is a small function without files or network, tested in every
order of a small world: `core/network/src/marks.rs`,
`core/storage/net/src/roots.rs`.

## App by app

| App | Keeps | Its own version of a shared need | Belongs in | Lines that would go |
|---|---|---|---|---|
| Mail | messages; one list with read, spam, labels; drafts | list with merge, pending entries | files; records for the list; saves for drafts | 330 |
| Photos | originals, pictures; an entry for each photo; albums | join of entries and albums, refresh by stamps, trash | files; records for entries and albums | 250 |
| Movies | films, titles; each person's place and rating | field merge, refresh, trash | files; records for places first, titles later | 280 |
| Music | songs; playlists, ratings, podcasts, history | four merges, refresh, trash | files; records for all personal ones | 480 |
| Passwords | one sealed file for each item | trash, conflict copies | stays; records last, if at all | 0 now |
| Pages | text as Loro updates; a journal | its journal on the device | stays; the journal through `kept`, appended to | 40 |
| Projects | issues and their changes | change log and merge, judged by role | records in a shared space, before it ships a log of its own | 300 |
| Monty | memory, corrections | merge with marks for deleted ones | records | 220 |
| Games | world backups and their list | list of versions | files; storage's versions are the list | 60 |
| AI | chats, keys, settings | conflict loader, key merge | records for chat lists and keys; saves for the answer | 70 |
| Backups | settings of all devices | one shared file | records, one for each device | 80 |
| Git | packs, conversations | merge of conversations | stays: it is Git's own form, partly public | 0 |
| Uptime, org, family | what services say | small caches | stays; security counters through `kept` | 0 |
| Files | names and pins | none left once the drive is whole in core | drive | 0, moved |

Moved, not removed: the cache of recent things (316 lines, written for Photos
and used by Movies) goes into core/storage; the drive's part that keeps and
decides goes from app/tauri into core/drive.

Trash is written five times. It is one rule (a deleted thing can come back for
so many days, then its bytes go), and becomes one with records.

## What does not move, and why

Everything in core is tested in every queue run and part of it is proved, so a
line there costs more than a line in an app.

- **What things mean**: a photo's date, a spam score, when a film counts as
  watched, how a comment changes an issue.
- **Search**: each app looks for different things. Records gives a word index
  over its own fields and no more. No index is shared by two apps: that would
  let one see the other's.
- **Page text** (Loro) and **Git**: their formats are their own.
- **Lists of running work**: progress is an app's. Which files are still to be
  imported is a save.

## What it costs, before anything moves

A design says what one change costs with 10, 10,000 and 1,000,000 items: bytes
to the boxes, bytes to the disk, requests, memory. A test holds the number.
Two costs seen while reading, to be put right first:

- Most apps write storage's whole catalog again after each save, though the
  save is already on the disk by itself. With a hundred thousand files that is
  a long list written for one favourite.
- Movies, Photos and Music write their whole local state for each change.

## Order

1. `kept`: one way to read and write a file on the device.
2. The harness: every app, the same faults, at any moment between an action and
   the boxes having it.
3. The drive's keeping part into core.
4. Records, when it meets its gate: nothing confirmed is lost after a damaged
   file, an older copy of the folder, two programs at once or a key change;
   and its cost is held at all three sizes, also on a phone.
5. First app: Movies' places. Few records, each small, and a lost one costs a
   person a minute. Then Monty, Music's personal records, Mail's list, Photos.
