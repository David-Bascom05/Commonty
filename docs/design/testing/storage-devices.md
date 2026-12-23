# Testing storage on a device

The client side of storage as the app uses it: `app/device`'s wrapper over
`core/storage`'s client. Written 2026-12-23 against main at 576fb16.

## Summary

The three biggest holes:

1. **Nothing ran two of the app's own steps at once on one device.** A sync
   while the uploader sends deletes what was just uploaded, and the save is
   recorded as on the boxes. Data loss, on main today.
2. **No two-device test went only the app's way.** Tests called `flush()` and
   `sync()` themselves, so late uploads, names listed before their bytes and
   dropped signals did not show.
3. **Deleting and getting back, shared spaces and a restart have no
   two-device test through the app at all.**

The first thing to build, built here: `app/device/src/two_devices.rs`.

## Faults found

Each is a test named `known_fault_*` that asserts today's behaviour and fails
once the fault is fixed, with what to assert instead.

1. **A sync during an upload deletes what was uploaded** (data loss).
   `known_fault_a_sync_during_an_upload_deletes_what_was_uploaded`. The
   uploader notes each piece as a stray (`upload.rs`, `start_upload`), then
   sends with the client free. A signal's or the clock's sync then runs
   `clean_strays` (`client.rs`), which finds no stripe for the bundle yet and
   deletes the pieces. `finish_upload` records the bundle `Stored`. No other
   device can read it. The only copy left is in the writer's cache; whether
   anything later sends it again is not verified (nothing did in the test).
   A fix, for the storage owner (storage is frozen, so not made here):
   `clean_strays` leaves a stray whose bundle is between `start_upload` and
   `finish_upload`. That set has to be remembered in memory, because a direct
   upload's bundle is not in the catalog until it finishes. Tried as a
   throwaway patch: it turns tests 1 and 2 around and leaves the rest passing.
2. **The same for an import sent straight to the boxes** (`put_source` in
   `app/photos`), where the loss is total: no copy is cached, so the importing
   device cannot read it either. Only the source the import read still has it.
   `known_fault_a_sync_during_a_direct_upload_loses_the_only_copy`.
3. **A signal that arrives while a sync holds the client is dropped**
   (`known_fault_a_signal_during_a_sync_is_dropped`, `app/device`). The
   change waits for the next signal or the hourly sync.
4. **Saves made within one second are taken in from the inbox in random
   order** (`known_fault_saves_in_one_second_are_taken_in_in_any_order`), so
   an older content of a file can end up current.
5. A save stays on its device until that device's next sync, and is then
   listed elsewhere before it can be opened (`known_fault_a_save_stays...`,
   `known_fault_a_file_is_listed_elsewhere...`). PR #465 fixes these.

## 1. Promises

| # | Promise | Written in |
|---|---------|------------|
| 1 | A save the app accepted is never lost: not by a lock, a quit, a crash or being offline. | storage.md, Devices and Speed |
| 2 | What the app records as on the boxes is there, and the owner's other devices read it. | storage.md, Data |
| 3 | Two devices changing one file keep both versions. | storage.md, Devices |
| 4 | Deleted data can be got back for at least 90 days, with no override. | storage.md, History |
| 5 | Protected files survive losing any one home. | storage.md, Home-loss protection |
| 6 | The recovery key alone brings everything back. | storage.md, Emergency recovery |
| 7 | Only the owner reads; a revoked device opens nothing written after. | storage.md, Keys |
| 8 | A locked device still saves and uploads, and reads nothing. | app.md |
| 9 | A change on one device shows on another in under 1 s on one network, 2 s across homes. | feed.md, What it must show |
| 10 | Without a signal, devices still sync at least hourly. | feed.md (`SAFETY_EVERY`) |
| 11 | Reading and saving never wait for a sync or an upload. | storage.md, Speed |
| 12 | A device back after a week is caught up within seconds, files aside. | storage.md, Speed |

## 2. Today

| Promise | Tested by | Not tested |
|---------|-----------|------------|
| 1 | `crash.rs` (every write step), `a_save_during_a_sync_survives_a_quit`, `a_security_counter_never_waits_in_the_inbox` | two saves of one file in the inbox; a quit during an upload through the app |
| 2 | `no_stripe_is_recorded_before_every_piece_is_on_its_box`, `the_cache_keeps_a_bundle_whose_piece_on_a_box_is_short_or_wrong` | anything that runs between an upload's steps and deletes |
| 3 | `offline_devices_keep_both_edits_and_agree`, `merged.rs` (bare client) | through the app, until now |
| 4 | `retention.rs`, `put_get_list_delete_history_restore` | getting back on a second device, through the app |
| 5, 6 | `recovery.rs`, `e2e_recovery.rs`, `e2e_close.rs` | a recovery while a device still has unsent work |
| 7 | `devices.rs`, `first_invite_sign_up_join_approve_ways_in_and_revoke` | |
| 8 | `unlocks_with_the_key_store_and_saves_while_locked` | arrival on a second device, until now |
| 9 | `a_change_on_one_device_is_on_another_within_a_second` | the app's own path: it calls `flush()` and `sync()` itself |
| 10 | `syncs_while_unlocked_when_due_and_boxes_away_do_not_stack` | |
| 11 | `reads_stay_instant_during_a_sync`, `..._an_upload` | |
| 12 | speed checks in storage | on a second device through the app |

Shared spaces and the Files drive (branch `files-drive-port`, not on main)
have no two-device test through the app.

Why the faults were missed:

| Fault | The test that should have caught it | Why it did not |
|-------|-------------------------------------|----------------|
| Sync during upload deletes pieces | `reads_and_saves_never_wait_on_an_upload` | It reads and saves while pieces are in flight, and syncs only after. |
| Save not sent, name before bytes (#465) | `a_change_on_one_device_...within_a_second` | It calls `flush()` and `sync()` itself. |
| Signal dropped | the same | It never signals a busy client. |
| Inbox order | `a_save_during_a_sync_survives_a_quit` | One save. |
| A wrapper dropped trait calls (#481) | a box test through `app/device`'s `Reach` | None called the dropped calls through it. |
| An unlock without the users service dropped apps (#479) | `e2e_unlock.rs` | It did not exist. |

## 3. Prior art

Read for this page; what the sources say, in our words.

- Dropbox Nucleus: every random choice comes from one logged seed; one test
  perturbs the three file trees and drives the planner to convergence,
  another runs the whole engine on a fake disk, server and clock with
  reordering and crashes; a slower suite uses a real server because mocks
  hide protocol bugs.
  <https://dropbox.tech/infrastructure/-testing-our-new-sync-engine>
- Hughes and others tested Dropbox and two like it as black boxes with
  QuickCheck and found lost and resurrected files; shrinking was slow because
  of real timing.
  <https://www.cis.upenn.edu/~bcpierce/papers/mysteriesofdropbox.pdf>
- Syncthing runs real instances against each other in integration tests.
  <https://github.com/syncthing/syncthing/tree/main/test>
- CouchDB compacts both ends while a writer and replication run, then
  compares. <https://github.com/apache/couchdb/tree/main/src/couch_replicator/test/eunit>
- PouchDB applies random actions across two databases and checks they end
  equal. <https://github.com/pouchdb/pouchdb/blob/master/tests/fuzzy/test.fuzzy.js>
- Loro fuzzes action sequences over several replicas.
  <https://github.com/loro-dev/loro/tree/main/crates/fuzz>
- git's collector keeps unreachable objects younger than two weeks, and its
  manual says this narrows the race with writers without closing it.
  <https://git-scm.com/docs/git-gc>
- Kopia tests maintenance running between an upload and the save of its
  snapshot, with a fake clock. This is our fault 1.
  <https://github.com/kopia/kopia/tree/master/tests/maintenance_upload_test>
- restic takes an exclusive lock to delete, and fixes the order of writes.
  <https://github.com/restic/restic/blob/master/doc/design.rst>

No published test account of iCloud sync was found.

## 4. What to build, best first

| # | What | Would have caught | Cost | Runs |
|---|------|-------------------|------|------|
| 1 | Two devices driven only as the app drives them: fixed stories and a seeded walk (built) | faults 1 to 5 and #465 | done | every queue run, about 15 s |
| 2 | Something else happening at every pause of the uploader and of a sync. Built: save, overwrite, delete, lock and a signal during a send. Left: quit, pauses inside a sync, the same as steps of the walk | faults 1 and 2 | under a day left | every queue run, a few seconds |
| 3 | Stories for delete and get back, shared spaces, restart, recovery with unsent work, the Files drive once merged | unknown | a day each | every queue run |
| 4 | The previous release's client beside today's on one box | this week's old-beside-new faults | several days (building the old release) | on demand |
| 5 | Mutation testing of the sync and upload paths, to find asserts that are missing | missing asserts | a tool, see 5 below | on demand, hours |
| 6 | A Lean model of upload, stray and clean-up, with the storage owner's fix | fault 1 | days | proofs |
| 7 | `core/sim` under the walk, once on main and once the client's clock can be given to it | rare orderings, replayed from a seed | a week; needs storage product code | every queue run |

Not worth it now:

- proptest over two-device stories: shrinking with real boxes is slow, and the
  seeded walk prints its story.
- More fuzzing for this system: decoding belongs to storage's own tests.
- A lint against dropped trait calls: #481 removes the default answers, so the
  compiler does it.

Nothing to delete. `a_change_on_one_device_is_on_another_within_a_second`
takes the shortcuts but holds the timing promise.

## 5. New libraries

None for 1 to 3. For 5: `cargo-mutants` (MIT), a development tool installed
beside cargo and linked into nothing; writing our own is not worth it. Its size
was not measured. It goes to David.

## The harness

`app/device/src/two_devices.rs`, part of `cargo test -p commonty-app-device`.
Two `Device`s, a users service and one box, all in the test's process. A story
does only what a person or the app's loops do. It never calls `sync` or
`flush`. Where the app waits for time (the hourly sync), the device's last-sync
time is moved back. The box is reached directly, with the signal feed, or
through a proxy that can be cut (offline).

The uploader is one process-wide loop, so stories run its body themselves,
except the one that needs the real loop.

The walk (`any_order_of_work_...`) does 30 steps over two names for each of 4
fixed seeds, then settles and checks: both devices show the same files, every
listed file opens, and no content is gone that nobody replaced or deleted
after seeing it. A failure prints its story and seed. `TWO_SEED=<n>` replays a
seed's choices and `TWO_SEEDS=<k>` runs more; timing inside the box and the
device is real, so a replay is not exact. The walk avoids the known faults: it
never syncs during an upload and saves a name once per lock.
