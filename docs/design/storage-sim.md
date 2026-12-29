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
call landed, crashes in the middle of a commit (before a call is sent, once it
was made, or sent and never made), files held open, times in whole seconds and
files of the same bytes saved in one of them.

File content is an id and a length in the fast mode.

### Not yet simulated

- The storage client itself in the fast mode, its outbox, its upload and
  repair planning, cleanup, Trash and restore. They need the client's disk,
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

Measured on 4 cores (release): 19.4 years in 3.0 s, 6.6 years a second,
144,000 operations and 174,000 storage calls a second, with every fault on and
renames off (runs with renames fail early today). A hundred years takes about
15 seconds. The speed check
(`.github/storage/speed.py`) builds main and the change, runs both in turns on the
same machine and fails where the change is over a quarter slower, so no machine
fails it by being slow. The cost is mostly the
real code: the tree is rebuilt and the index listed after each commit, and both
allocate.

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

Not yet checked: who may read what, and space used returning to what the files
need.

## What the judge allows

*Differs* asks whether a folder's files are what its person did. Where others
change the same files meanwhile, more than one end is right. Each rule stands in
plain words, then exactly, as in `records-safety.md`; **Tested** names the runs
that failed without it (`found.rs`), all of them the judge's mistake. A rule
excuses the place of a file only. *Lost* and *Unseen* know no exception.

**J1. A file two devices saved over at once is not followed.** Storage cannot say
which of the two it went on as, so a move of it not yet made is not made: both
show where it was.
Exactly: a move is excused if a version with the content it carried, or one that
came of it, has more than one version based on it. Read from the index's
versions, not from the client's own answer (`became`).
Tested: `judge_a_version_two_devices_saved_over_is_not_followed`.

**J2. A file moved out of a space is a space's file until the move is made**,
through further moves and new bytes. A space does not say what became of a
version, so once another member has saved over it, moved or deleted it, the move
is not made.
Exactly: a content put at a place where a move not yet compared brought the
content before it counts as moved there too, and out of a space if that one was.
Tested: `judge_a_file_out_of_a_space_stays_one_when_moved_again_or_written_on`.

**J3. The same bytes again are another version.**
Exactly: J2 holds from the first change another member made on that content
since the folder was last compared, whatever it put there. And a moved file that
shows what another device saved in it meanwhile is still the file that was moved.
Tested: `judge_the_same_bytes_again_are_another_version`,
`judge_a_moved_file_that_shows_a_newer_save_is_still_the_moved_file`.

**J4. Nothing is removed that the folder did not show.** Storage's file hidden
under a new one of its name comes back when the new one goes.
Exactly: a stored file the folder does not show is excused only if its content was
never shown on this device, or if it was a conflict copy that storage listed
under the plain name already, with a change waiting there, when it was removed.
Tested: `judge_a_file_hidden_under_a_new_one_is_not_removed_with_it`.

**J5. A conflict copy may have another copy's name.** Of several copies from one
device, all but the first have their version's number in the name, so a rename of
their folder can name them anew.
Exactly: a stored conflict copy the folder does not show under that name is
excused by this rule only if the folder shows copies of the same file with the
same bytes, as many as storage has. (One that storage itself lists as a conflict
and the folder does not show was never a failure: a copy too many is a nuisance,
not a loss.)
Tested: `judge_a_conflict_copy_may_have_another_copys_name`.

**J6. After a quit each save is there once, and what was sent is done.** The
drive's notes of what it sent (`core/drive/src/quit.rs`) are on the simulated
disk; none is written once the program stopped.
Exactly: right after the restart, no content saved before the quit is stored
under two names; a rename or deletion made again has taken the file, by its
version, from its old name; and no file this device put aside, holding what it
held then, is left under the name it was put aside to (`(moving)`).
Without the notes 733 of 6,000 runs fail; with the deletions not made again, 322
of 12,000; with the files put aside not given their names, 2 of 20,000.
Tested: `core/drive/tests/quit.rs`, on the real client, and
`judge_a_file_of_the_same_bytes_is_not_the_one_deleted`.

A looser judge must still see a broken drive. Six faults put into the stage by
hand, 2,000 runs in each of two setups, failures seen before these rules and after:

| Fault | Before | After |
|---|---|---|
| one save elsewhere undoes a move | 3 | 2 |
| any new listing undoes every move out of a space | 1,121 | 1,121 |
| a move is forgotten once its new bytes are stored | 70 | 68 |
| a deletion is forgotten when its file is listed under another name | 33 | 31 |
| some deletions are never sent | 2,237 | 2,237 |
| a file moved over another in another root lands beside it | 304 | 279 |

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

Seen and not yet kept as tests:

- A space's deletion can remove a content its program never saw (it has no
  base).
- A space's save staged and not committed is lost in a crash: the app keeps
  staged saves for own files only.
- Two conflict copies from one device get the same name, so one cannot be opened
  by name. It needs saves on a stale base, which only the drive's calls make.
- A folder made in a space disappears after a commit while it is empty; a
  rename of it then is refused.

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
