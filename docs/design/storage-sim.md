# The storage simulator

A deterministic simulator of people and devices using files, in the spirit of
TigerBeetle's VOPR. One seed makes one script of steps; a script runs the same
way every time on every machine; a failing script is cut down to a short one and
told as a story with its seed. It lives in `core/storage/sim`.

Randomness, shrinking, run reports, seeds on every core and speed come from
`core/sim` (`sim.md`), which knows nothing of files; this crate is its
`Storage` model. Its boxes and faults are still its own, not yet `core/sim`'s
`Disk` and `Net`: they act on storage calls, not on bytes.

## Threats it is for

A change that loses, hides, misplaces or silently replaces a person's file:

| Threat | Test |
|---|---|
| a save dropped between the folder and storage | `found.rs`, `gate.rs` |
| a file under the wrong name after renames | `found.rs` |
| a new save replacing one its writer never saw | `found.rs` |
| a change that can never commit, holding up what follows | `found.rs` |
| a deletion that Trash does not offer back; a put back that writes over a newer file | `gate.rs`, `found.rs` |
| devices that never agree; thinning that changes the listing | `gate.rs` |

## What is real and what is simulated

Real, called as they ship:

- the drive's stage (planning, batches, settling), its tree builder and its
  mass-change guard (`core/drive`);
- a space's store: save targets, conflict names, moves and deletions
  (`core/drive/src/space.rs`);
- the index: merging, listing, heads, conflict names, forgetting
  (`core/storage/core`), and history thinning.

Mirrored in the simulator (`remote.rs`): what the client adds to the index for
a save, rename, folder rename, folder entry and deletion
(`core/storage/store/src/drive.rs`). The real mode holds the mirror to the
client: the same scripts with each device's own files kept by the real
`Client`, with real bytes, chunking, sealing and erasure coding on three boxes
in memory. It has one device, and no truly empty file (a file's bytes carry its
identity, sixteen at least).

Also mirrored, from `app/tauri/src/drive`: the order the worker runs a batch in
(own files, then spaces), a space's own-files calls, and what survives a crash
(staged saves of own files only).

Simulated: the clock (and each device's skew), the order devices act in, the
boxes (three index copies that are wiped, stop listening and receive things
late and twice), calls refused partway through a commit, answers lost after a
call landed, crashes in the middle of a commit, files held open.

File content is an id and a length in the fast mode.

### Not yet simulated

- The storage client itself in the fast mode, its outbox, its upload and
  repair planning, cleanup. They need the client's disk,
  clock and randomness behind interfaces (below). `core/storage/store/tests/sim.rs`
  still covers box failures and repair.
- Torn and lost writes, bit rot, full and slow disks, lying boxes, an old
  client beside a new one.
- Sharing and revoking of spaces, members with different rungs, Photos.
- Appends, odd names beyond spaces and non-ASCII, folders nested more than one
  deep, folders with thousands of files.

## A year of traffic

One household: 60 file operations a day (make, save, rename, move, delete), so
21,900 a year. The reasoning: about four people, each making around fifteen
changes to files on a day they use them; a photo backup adds files but not
through this folder. It is an estimate, not a measurement; change it in
`OPS_PER_YEAR`. Only operations that happened are counted: idle time costs
nothing and counts for nothing. The speed test's runs are independent short
households, so no run has a years-deep history, and the figure does not show how
cost grows with one.

Measured on 4 cores (release): 11 to 15 years a second, 250,000 to 310,000
operations and 300,000 to 380,000 storage calls a second, with every fault on and
renames off (runs with renames fail early today). A hundred years takes about
7 seconds. The speed test fails under 8 years a second. The target is 40.

About three quarters of the instructions are the real code: `tree::build`, the
stage's record and take, and the index's merge, listing and heads. A tree, a
view and a merge are made only when something changed, and the speed test runs
with glibc told to keep freed memory (`GLIBC_TUNABLES`), which alone is worth
a quarter.

The product's own costs at size, one core of the same machine:

| files | `tree::build` | index merge | index listing |
|---|---|---|---|
| 1,000 | 1.5 ms | 0.05 ms | 0.01 ms |
| 10,000 | 22 ms | 0.66 ms | 0.12 ms |
| 100,000 | 450 ms | 7.8 ms | 1.8 ms |

The app rebuilds the whole tree on each refresh (`app/tauri/src/drive/linux.rs`,
`snapshot_with`), so at 100,000 files each change costs half a second.

Trash and restore run too: a person takes files back out (`Client::deleted`
and `restore`, mirrored in the fast mode), and every file deleted here and not
replaced since must be offered there. With `bulk` set, a program fills a folder
with hundreds of files, so deleting it meets the mass-change question
(`core/drive/src/guard.rs`), answered either way.

With `share` set, a member loses their rung in the space and gets it back.
The gate holds every call to the rung as it is; the drive's stage goes by the
one the device last learned at a sync. What the drive is refused it keeps on
the device, and that counts as kept. Only the drive's side is checked: that the
boxes and Workers refuse a reader is not simulated.

## What must hold

The model is each device's folder as its person sees it, and the set of
contents saved and not since replaced or removed by someone who saw them.

| Failure | Meaning |
|---|---|
| Lost | a saved content is nowhere, not even in history |
| Unseen | it is in history only, replaced by someone who never saw it |
| Differs | once nothing waits, a folder's files are not what its person did (checked where no one else wrote meanwhile) |
| Refused | the drive refuses what its own folder shows |
| Stuck | faults have stopped and changes still wait |
| Disagree | devices have synced and list different files |
| Retention | thinning history changed what is listed |
| Trash | a file deleted here, and not replaced since, is not in Trash (one device) |

Not yet checked: who may read what, and space used returning to what the files
need.

## Running it

- The storage gate: `cargo test --release -p commonty-storage-sim`, fixed seeds
  and fresh ones (printed). `SIM_SEED=<n>` replays one.
- Nightly: `.github/workflows/sim.yml`, thirty minutes of new seeds; a failure
  is filed as an issue.
- By hand: `tests/explore.rs` (one shrunk story for each shape of failure).

While the drive's stage has the failures below, the gate and nightly assert
only what holds today: no Disagree or Retention under any fault; nothing Lost
with one device and no renames; everything with one device, no renames and no
faults. When the stage is fixed, `found.rs` fails; turn each story into a
passing test and widen the gate to every kind.

## What it found

**In released versions (v0.46, app-v0.12 and main): a disk full once loses
every later save** (`tests/disk.rs`). `Client::commit_log` writes a record in
two halves and, when the second fails, leaves the first in the log without
moving `log_len` back. The same process goes on appending after it; its saves
report success; reopening stops at the broken record and cuts it and
everything after it off, until a save that rewrote the whole catalog (about
`LOG_LIMIT` of log later). Fix: on any failure after the first byte, cut the
log back to `log_len`, or set `log_len` to 0 so the next save writes the
catalog whole.

**Also released: a write of file data that stops partway corrupts the next
file saved** (`tests/disk.rs`). `put_reader` appends sealed chunks to the open
bundle's cache file; a `write_all` that fails leaves part of a chunk there
while `rec.len` does not move, so the next chunk lands after it and is recorded
where the leftover is. The save reports success, `flush` succeeds, and the file
never reads back. `move_chunk` appends to the same file. Fix: cut the file back
to `rec.len` before appending (as `open` already does at start).

**In main, not yet released: a save that never reaches the log leaves the
next one unreadable** (`tests/disk.rs`). `commit_log` takes `pending` before
it writes, and drops it on failure. A bundle's own entry is recorded only when
the bundle is new or full, so a bundle first used by the failed save is never
recorded; the next save into it reads until a restart, then not at all unless
it was uploaded first. Into a bundle recorded before, the next save reports
done, the restart cuts its bytes off the cache file as never recorded, and
after an upload reading it panics (`decode_range`): the data is gone. v0.46 and app-v0.12 record the bundle every time and do
not have this. Fix: keep the entries when the append fails.

### In the drive (not released)


All in the Files drive on `files-drive` (the stage, the space store, or the
client's calls made for the drive). v0.46 and app-v0.12 have none of this code.
Each is a test in `tests/found.rs`; the first four are the bugs the task named,
found from random seeds.

1. A folder renamed onto a name another folder left in the same commit waits for
   ever.
2. A file made where another was renamed away from is dropped if it is held
   open when the rename commits: the rename settles the new file's entry too.
3. A save is dropped when its rename lands and the next call fails, by the same
   route.
4. A file moved over another between a space and own files is copied beside it:
   the old content keeps the name.
5. Names swapped in one commit (a three-way rename) end under the wrong names:
   the rename order has no way through a cycle.
6. A new file, saved before another device's file of the same name syncs in,
   commits on top of it: `Stage::plan` takes the version to replace from the
   tree at commit time, not from what the person saw.
7. A save after a move from a space to own files lands beside the file as a
   conflict: `SpaceStore` saves to own files with no base.
8. A rename in a space whose answer is lost is retried for ever ("no such shared
   file"), and holds up every later call there.
9. Put back after a mass deletion restores an earlier deletion over a newer
   file of the same name: the guard keeps every deletion of the last five
   minutes (`core/drive/src/guard.rs`), one the person has since made a new
   file for among them, and `Op::Restore` writes the old version on top.
10. Renaming a file over another leaves its old name in Trash, with content
    that lives on under the new name (`Client::deleted` says a rename's old
    name is not in it).
11. A file moved into a space the person may no longer write is deleted from
    their own files while the copy into the space is refused: the two halves of
    the move are separate calls, and the deletion does not wait on the copy. It
    stays in Trash and history.
12. A save a space refused, then moved out, leaves the stage waiting on the old
    name for ever.
13. Trash offers the older deletion of a name when the newer one was made with
    the clock behind: the head is picked by device time
    (`Client::head_of`, a rule v0.46 and app-v0.12 also have, though neither
    has Trash).
14. A deletion goes by name, without the version it was made on
    (`Op::Delete`'s base is not passed to the store): another device's newer
    save that synced in meanwhile is deleted unseen, and so is whatever holds
    the name when a deletion whose answer was lost is made again.

Seen and not yet kept as tests:

- A space's deletion can remove a content its program never saw (it has no
  base).
- A space's save staged and not committed is lost in a crash: the app keeps
  staged saves for own files only.
- Trash lists one entry a name: of two conflicting copies both deleted, one is
  in history only.
- A file deleted and saved anew, then the program restarted before the commit,
  comes back as a conflict beside the old file (the deletion is not kept, the
  save has no base).
- After a save lands with its answer lost, the next save goes on the old base
  and becomes a conflict with the person's own earlier save.
- A put back of committed deletions waits only in the stage: a restart forgets
  it, and the files stay in Trash.
- Two conflict copies from one device get the same name, so one cannot be opened
  by name. It needs saves on a stale base, which only the drive's calls make.
- A folder made in a space disappears after a commit while it is empty; a
  rename of it then is refused.

## The client's own state on a failing disk

`src/durable.rs` is a second model on `core/sim`: one device's saves,
deletions, restores, uploads and restarts on the real `Client`, with the disk
full at any write step (`boxes::Faults`) or the program stopped there with any
length of the unsynced log tail kept. After each step every name holds what was
last reported; after the last restart every content reported saved is in its
name's history. Stops and torn tails pass. It uses real files (in `/dev/shm`
where there is one) and the client's random keys, so a seed gives the same
steps and faults but not the same bytes on disk. It does not lose renames or
unsynced whole files, which needs the client on the simulated disk, and reaches
no write outside the client's `Faults` hook (bundle appends among them).

## Years of history

Measured on the real client, one device, a few small files saved several times
a day (`tests/years.rs` keeps the first):

- **The catalog never levels off.** About 490 bytes a save of a 4 KiB file, 325 of a 256-byte one (537 KB after 1,095
  saves, 2.7 MB after 5,475), since the default history rules keep every
  version of a file under 8 MiB. Over those five years a save went from 0.08
  to 0.21 ms, opening from 3 to 15 ms and rewriting the catalog from 2 to
  10 ms (tmpfs).
- **The app never thins or cleans up** (v0.46, app-v0.12 and main): the only
  caller of `thin_history` and `gc` I found is the CLI's `clean`. So large,
  often-changed files are never thinned in the app, and space is never freed.
- **Each `clean` publishes the index**, and a box retains every published
  copy: 10 MB on one box after six months of weekly cleaning, 1.3 MB without.
  Whether expiry bounds this is not checked; it needs signed time evidence.

## An old client beside a new one

`tests/mixed.rs` runs two devices of one owner as real `commonty-storage`
programs, one a release's and one this tree's, over the same boxes: saves,
deletes, syncs, uploads, cleaning and an update partway. After syncing, both
must list the same files, every save must be in its name's history and every
listed file must read back. Nightly, against v0.46 and app-v0.12; it uses the
programs' own clocks and keys, so it is not byte for byte. 150 runs of each
pairing found no refused command, lost version or disagreement.

**Found (v0.46, app-v0.12 and today): two conflict copies from one device
share a name** (`tests/twins.rs`). Only one opens by it; the other's content
is reachable through history alone.

## Uploads get slower with history (main, not released)

The same saves of 1,000-byte files to directory boxes, one flush each, on
tmpfs:

| saves | main | v0.46 | app-v0.12 |
| ----- | ---- | ----- | --------- |
| 100 | 22 ms | 1.1 ms | 1.0 ms |
| 400 | 65 ms | 2.2 ms | 1.5 ms |
| 800 | 122 ms | 3.9 ms | 2.2 ms |

About 0.15 ms more for each version there already is, so 1.5 s an upload at
10,000 versions if it stays linear (not measured). 95% of a flush is
`commit_recovery`, half of all time checking signatures
(`tests/years.rs` keeps the growth).

## The client itself in the fast mode

Measured before putting anything behind new interfaces. The client's own work
is small (a save 0.1 ms); a real-client run spent 95% of its time in `flush`.
The simulator now uploads every 16th batch, which took the real mode from
7,800 to 830 µs an operation with no change to shipped code, and the gate
compares four times as many seeds. The fast mode is at 16 µs. Closing that
gap needs signing and checking switched off inside the shipped client, a
switch this design does not add without a decision: a build that left it on
would accept anything.

## Harmed boxes

`src/boxes.rs` runs the real client against three directory boxes (two data
pieces and a spare) while pieces rot, are cut short or go missing and whole
boxes are wiped, with repairs and restarts between. While only one box has
been harmed since the last full repair, everything uploaded reads back with
the device's own copy gone. It holds: 200 runs and the gate and nightly runs
found nothing. Appending is, to the client and the drive, a save of the longer
file. Not covered: a box that answers falsely over the network, slow disks,
space used returning after deletion (retention keeps it, and expiry needs
signed time evidence), and who may read what beyond the drive's side.

## Status

Still to do, in order: full disks, torn and lost writes and an old client beside
a new one (the first two need the client on the simulator's disk); years-deep
histories, where cost and size must level off; the client behind the
interfaces below, so the fast mode runs it and not a mirror. The speed target
of 40 years a second is not met: see A year of traffic.

The gate asserts only what holds with the bugs above standing. As each is
fixed, its test in `found.rs` fails: make it `mended` and widen `gate.rs`.

## What the drive could give the simulator

- A way to read and rebuild the stage's waiting changes, so a crash restores
  what the app really keeps rather than a mirror of it.
- The batch order and what survives a crash moved from `app/tauri` into
  `core/drive`, so the simulator runs them.

## Next: the client behind interfaces

The client reaches the clock, disk and randomness directly (it has a settable
`clock` already). Putting these behind narrow traits lets the fast mode run the
client itself and drop the mirror. Every place, outside tests (line numbers):

| File | clock | disk | network | randomness | threads |
|---|---|---|---|---|---|
| `storage/store/src/boxes.rs` |  | 209, 211, 220, 222, 255 … (25) |  | 262 | 329, 391, 421, 444 |
| `storage/store/src/cli.rs` |  | 59, 60, 63, 66, 74 … (13) |  | 330 |  |
| `storage/store/src/client.rs` | 1237, 1242, 2420, 2421, 3551 … (8) | 331, 447, 451, 455, 472 … (61) |  | 483, 512, 801, 824, 1677 … (15) | 67, 313, 330, 331, 342 … (20) |
| `storage/store/src/coverage.rs` | 39, 44, 67, 119 | 52 | 36, 39, 62, 103, 115 … (6) |  |  |
| `storage/store/src/crypto.rs` |  |  |  | 37, 39, 45, 93 |  |
| `storage/store/src/direct.rs` |  | 226, 247 |  | 113 |  |
| `storage/store/src/drive.rs` |  | 318, 323, 328 |  |  |  |
| `storage/store/src/inbox.rs` |  | 47, 50, 80 |  | 72 |  |
| `storage/store/src/keys.rs` |  |  |  | 75, 278 |  |
| `storage/store/src/mine.rs` |  |  |  | 381 |  |
| `storage/store/src/nofollow.rs` |  | 17, 42, 52, 59, 65 … (36) |  |  |  |
| `storage/store/src/outbox.rs` |  | 11, 27, 28, 30, 43 … (19) |  |  |  |
| `storage/store/src/paged.rs` |  | 76, 87, 90, 94, 97 … (9) |  |  |  |
| `storage/store/src/paged_set.rs` |  | 29, 132 |  | 142 |  |
| `storage/store/src/pin_ledger.rs` |  | 238, 278 |  | 198, 248 |  |
| `storage/store/src/pipeline.rs` |  |  |  | 72 | 29, 48, 67, 68, 69 … (6) |
| `storage/store/src/plan.rs` |  | 170 |  |  |  |
| `storage/store/src/public.rs` | 686, 726, 727 | 158, 180, 438, 635, 682 … (8) |  |  | 453, 564, 627, 628, 636 … (6) |
| `storage/store/src/purge.rs` |  | 297, 359, 418, 428, 429 … (7) |  |  |  |
| `storage/store/src/recovery.rs` |  | 59, 422, 423, 439, 440 … (17) |  | 215, 421 | 415, 424 |
| `storage/store/src/recovery_client.rs` | 1517, 1519 | 159, 171, 177, 191, 227 … (31) |  | 1583, 1584, 1585 |  |
| `storage/store/src/reference_index.rs` | 429 | 61, 377, 392, 407, 429 |  | 239, 277 |  |
| `storage/store/src/repair.rs` |  | 537 |  | 147 | 140, 153, 218, 512, 529 … (7) |
| `storage/store/src/retention.rs` |  | 445, 448, 454, 564, 587 … (23) |  | 67, 363, 424, 787 | 461, 556, 576, 581, 624 … (6) |
| `storage/store/src/retention_lifecycle.rs` | 256, 261, 469, 470 | 78, 249, 250, 329, 537 |  |  | 470 |
| `storage/store/src/retention_rpc.rs` |  | 25, 143, 155, 162, 166 … (20) | 356, 358, 393, 441 |  | 264, 267, 404, 405, 408 … (7) |
| `storage/store/src/shared_authority.rs` |  | 30, 50, 61, 72, 77 |  | 37 |  |
| `storage/store/src/staging.rs` | 181 | 69, 72, 75, 78, 110 … (11) |  | 50, 66 |  |
| `storage/store/src/time_evidence.rs` | 276, 279 |  | 250, 260 | 358, 362, 399 | 237, 245 |
| `storage/store/src/upload.rs` |  | 380 |  |  | 28, 427, 428 |
| `storage/store/src/usage_index.rs` | 275, 277, 336, 341, 351 | 52, 53, 54, 67, 68 … (31) |  | 65 | 29, 50, 298, 334 |
| `storage/net/src/arbiter.rs` | 187, 188 |  | 333, 334, 342, 344, 348 … (7) | 52 |  |
| `storage/net/src/backoff.rs` |  |  |  | 46 | 22 |
| `storage/net/src/bin/commonty-retention.rs` |  | 46, 47, 55 |  |  | 91, 95, 98, 101 |
| `storage/net/src/bin/commonty-storage-box.rs` |  | 63, 372 | 493, 530, 564, 565, 566 … (6) |  | 400, 444, 448, 478, 481 … (10) |
| `storage/net/src/bin/commonty-storage.rs` | 164, 166, 411, 415 | 149, 249, 254, 259, 283 … (14) |  |  | 9, 10 |
| `storage/net/src/bin/retention/custodian.rs` |  | 26, 27, 28, 37, 40 … (12) | 167 | 50, 71 | 162, 164 |
| `storage/net/src/bin/retention/rootfs.rs` |  | 63, 109, 111 |  | 104 |  |
| `storage/net/src/bin/retention/snapshots.rs` | 20, 21, 105, 112 | 55, 56, 58, 61, 67 … (21) |  | 96, 247 | 19, 21 |
| `storage/net/src/closed.rs` |  | 99, 111, 113, 115, 117 |  | 91 | 79, 104 |
| `storage/net/src/compute_now.rs` |  |  | 94 |  |  |
| `storage/net/src/config.rs` |  | 249, 260, 377, 389 | 171 | 387 |  |
| `storage/net/src/convert.rs` |  |  | 188 |  | 45, 47, 53, 141, 168 … (10) |
| `storage/net/src/disks.rs` |  | 42 |  |  |  |
| `storage/net/src/game.rs` | 99, 101, 102 |  | 161, 193 |  | 191 |
| `storage/net/src/link.rs` |  |  |  |  | 265, 273, 359 |
| `storage/net/src/listed.rs` |  | 49, 97, 123, 161 |  |  |  |
| `storage/net/src/network.rs` |  |  |  |  | 115 |
| `storage/net/src/noise.rs` | 62, 72, 76, 92, 98 … (7) |  | 59, 71, 74, 84, 91 … (14) |  |  |
| `storage/net/src/public.rs` |  |  |  |  | 77, 108 |
| `storage/net/src/public_fetch.rs` | 123, 132, 144, 147, 149 |  |  |  | 132, 140, 144, 208 |
| `storage/net/src/reach.rs` |  |  |  | 307, 312 |  |
| `storage/net/src/relay_budget.rs` |  |  |  |  | 70, 76 |
| `storage/net/src/relay_check.rs` |  |  |  |  | 48, 53, 56, 152 |
| `storage/net/src/relay_gate.rs` |  | 205, 317, 339, 341, 342 … (6) |  |  | 173, 213, 224 |
| `storage/net/src/remote.rs` | 401, 407, 426 |  |  |  | 64, 100, 140, 187, 369 … (6) |
| `storage/net/src/resource.rs` | 33, 124, 127 | 47, 51, 56 |  |  | 34, 88, 90, 91, 111 … (6) |
| `storage/net/src/server.rs` |  | 1350, 1351 |  |  | 84, 86, 90, 109, 230 … (9) |
| `storage/net/src/service.rs` | 103, 115 | 725 | 29, 38, 892, 895, 896 … (8) | 625 | 93, 174, 177, 182, 195 … (13) |
| `storage/net/src/shared.rs` |  |  |  | 104, 375 | 54, 57, 60, 83, 84 … (7) |
| `storage/net/src/status.rs` |  | 53, 54, 174 |  |  |  |
| `storage/net/src/wire.rs` | 371, 372 |  |  | 195 |  |
| `drive/src/tree.rs` |  |  |  |  | 545, 549 |
