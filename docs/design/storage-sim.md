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
identity, sixteen at least). A few seeds give it every byte of each file.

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

What a year costs is held in counts, which are the same on any machine
(`tests/speed.rs`): 26,477 store calls, 8,070 commits, 6,141 syncs and 2.9 GB
saved, a change of more than +5 % or -10 % failing. Speed is printed and has
no limit, a shared machine's varying by half: 7 to 15 years a second on 4
cores (release) have been measured. The target is 40.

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

Where the fast run's time goes (instructions, 600 runs on one thread):
allocation about 36%, hashing 7%, and by caller the drive's own
`tree::build`, which rebuilds the whole tree after each change, 37%, and the
storage index's merge 11%. Only 18% of those builds had the same input as an
earlier one, so keeping built trees would gain some 7% at most. 40 years a
second needs the drive to update its tree in place, not to rebuild it.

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

**Fixed here: four ways a full disk lost saves** (`core/storage/store/tests/disk_full.rs`).

- A record half written stayed in the log, later saves went after it, and
  reopening stopped there: all of them lost.
- Half a chunk stayed in the open bundle's file, so the next file was recorded
  where it was and never read back.
- A record not written took its entries with it, the new bundle's among them:
  the next file in that bundle was unreadable after a restart, or, the bundle
  already recorded, cut off and gone, and reading it panicked.

A commit that fails now leaves the next one writing the whole catalog, and a
bundle's file is cut back to its recorded length before more goes into it.

### In the drive (not released)


All in the Files drive on `files-drive` (the stage, the space store, or the
client's calls made for the drive).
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
    the clock behind: the head is picked by device time (`Client::head_of`).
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
name's history. It uses real files (in `/dev/shm`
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
- **The app never thins or cleans up** (main): the only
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
listed file must read back. Nightly, against released programs; it uses the
programs' own clocks and keys, so it is not byte for byte. 150 runs of each
pairing found no refused command, lost version or disagreement.

**Conflict copies are listed each under its own name**
(`core/storage/store/tests/conflict_names.rs`).

## Uploads slowed down with history (main; mostly fixed here)

The same saves of 1,000-byte files to directory boxes, one flush each, on
tmpfs:

| saves | main | fixed |
| ----- | ---- | ----- |
| 100 | 22 ms | 10 ms |
| 400 | 65 ms | 18 ms |
| 800 | 122 ms | 30 ms |

`check_recovery` asks for every bundle's keep record on each upload, and each
box's copy had its signature checked again. A signature that held is now
remembered for those very bytes, and whether its signer counts is still asked
each time (`threat_a_remembered_signature_vouches_for_nothing_else`;
`tests/years.rs` keeps the growth). The memory lasts as long as the client is
open.

What still grows, about 0.03 ms a version: listing what a box holds
(`usage_index::reconcile` walks it), encoding and hashing the whole catalog,
and one pass over the bundles.

## The real client's speed

`Storage { real: true }` keeps a device's own files in the real `Client`, with
no change to shipped code. An operation costs about 110 µs there and 30 µs in
the mirror (release, 4 cores), after what the test does around the client:

| | µs an operation |
|---|---|
| every byte of each file, files on disk, the shared thread pool | 1,200 |
| the client's files in memory (`/dev/shm`) | 650 |
| and a file as its sixteen bytes of identity (`whole` for every byte) | 530 |
| and each run on a pool of its own thread | 110 |

What is left is the client's own: signing, compression contexts and
allocation. The gate compares 1,000 seeds with the mirror, neither side
thinning history (`keep_all`: the client here never does), and the seeds on
which they once parted.

Several devices are one account on the same three boxes in memory: the first
makes it, the others join with its recovery key, and each learns of the
others' files by its own sync. Held to the mirror with `together` set, where a
device tells the boxes of its files only as it syncs, as the client does.

The client's ids and keys come from the seed (`seeded-chance`, a feature for
tests, `core/rust.nix`): which of two files made at one name in one second
keeps it is told by them.

In these walks a box is wiped, has a byte of every piece flipped, is off for
a while, or has the next writes to it held on the way, to land later. A held
write is answered as not done, and may be held on every box at once. Pieces
are two of three, so one box may be wiped, rotted or off at a time: before
another is, and before any after writes were held, every device syncs and
repairs, or the harm is passed over. Held writes land before that repair, or
after every device's last sync.

Each walk ends with a device that joins then and reads every file from the
boxes, which must be what the first device lists. A wiped or rotted box must
change nothing: the gate and the long run compare each walk with its `sham`,
which repairs at the same steps and harms nothing, and hold no write in either
(`on_time`), since a wiped box no longer has what was late or old. Writes of what names a
device's files are held only where asked (`late_lists`, by hand).

`tests/together.rs` has two devices add boxes and spread the same files at
the same moment. Each keeps its own list of boxes, so neither need have heard
what the other did. A seeded turnstile lets one at a time through to the boxes
and may change over between any two calls, so a seed is one interleaving. At
once and after settling, a newly joined device reads every file, then again
with each box off in turn; on the gate's fixed seeds a repair also has nothing
left to report. Many seeds by hand: `SEEDS=20000 cargo test --release -p
commonty-storage-sim --test together -- --ignored --nocapture`.

10,000 walks of up to 200 steps with up to three devices take about 145 s on 4
cores, and the rate rises with the cores (3.8 times from 1 to 4). Run by hand:
`cargo test --release -p commonty-storage-sim --test speed -- --ignored --nocapture`.

The mirror stays for long histories. The client's cost per operation grows with
what it has stored (three devices: 1.3 ms an operation after 95, 3 ms after
450, 11 ms after 1,800, 42 ms after 7,500), so a year of a household, 21,900
operations, is seconds in the mirror and more than 15 minutes of a thread in
the client.

## Harmed boxes

`src/boxes.rs` runs the real client against three directory boxes (two data
pieces and a spare) while pieces rot, are cut short or go missing and whole
boxes are wiped, go away for a while or come back with old contents (the stale
box), with repairs and restarts between. While only one box has
been harmed since the last full repair, everything uploaded reads back with
the device's own copy gone. It holds: 200 runs and the gate and nightly runs
found nothing. Appending is, to the client and the drive, a save of the longer
file. Not covered: slow disks,
space used returning after deletion (retention keeps it, and expiry needs
signed time evidence), and who may read what beyond the drive's side.

## Stores that give no answer

`src/silent.rs`: a device and four boxes, the real client and the real box
repair. Any call of any store, by the device or by a box, to its own store or
a sibling's, may for any length of time get no answer (done or not), "busy", a
refusal, a late answer, or be done after the caller gave up. The arbiter may
not answer either. Nothing is damaged, so **no answer is never a fact about a
piece**: nothing is deleted, signed away, called damaged or copied again for
it (a rebuild after ten minutes of silence or more is allowed).

Seeds of 0..2000 that broke it, the first rule broken counted:

| | main | with #478 |
|---|---|---|
| a good piece called damaged | yes | none |
| a stripe's piece or record deleted | yes | none |
| a copy signed away | yes | none |
| a piece copied at once | yes | yes |

Still so with #478, both kept in `tests/silent.rs`: a box that answers nothing
at all, not even how much room it has, has its piece placed again at once by
the next recovery commit; and one that does say, while its reads and its
retention authority do not answer, too (`retention_capability()` with no
answer leaves the box out without noting that it did not say).

Chunk encryption is randomised, so a seed
does not fix which box holds which piece: the kept runs are tried 30 times,
and a failure found by a new seed may need several.

Not covered: the network layer under the store interface (#478's `busy`
answers between boxes), and a second device.

## Space comes back

`tests/space.rs`: random saves and deletes on three boxes, a keep-for rule,
then history thinned and space collected. The boxes then hold at most twice
what the live files take (a bundle is repacked once under half of it is
wanted), and every live file reads back. Without a folder rule history is kept
forever, and only the command line thins or collects: the app never does. One
device only, so the wait for other devices to see a mark is not covered.

## Status

Done: the simulator with its faults and operations, shrinking, coverage
counters and the speed test; the real client on a failing disk, against harmed
boxes and beside a released client; years of history; and fixes for the four
full-disk bugs, the shared conflict names and most of the upload slowdown.

Not done:

- The speed target of 40 simulated years a second: 7 to 15 on 4 cores. See A
  year of traffic.
- The fast mode still mirrors the client's commit rules; the real-client mode
  compares them. See The real client's speed: the walks run on the client,
  long histories on the mirror.
- Slow disks, and who may read what beyond the drive's side.
- The drive's and Trash's bugs belong to the drive rewrite. The gate asserts
  only what holds with them standing: as each is fixed, its test in `found.rs`
  fails; make it `mended` and widen `gate.rs`. `files-drive` at 2dc4a528 fails
  one of its own tests (`threat_a_folder_onto_a_name_just_left_loses_nothing`).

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

## Two more worlds

`tests/mixed.rs` runs two devices that each switch between a released program
and this one at random, several saves unsent (`SIM_STEPS` for longer runs).
`tests/recut.rs` saves with one of three boxes off, lets any device cut the
file anew later, and opens every file on every device after every step: no file
may be lost, and each opens without that device syncing first.

The faults that need the device to place a box's piece again run only with the
`home-loss-protection` feature, as that protection is off without it.
