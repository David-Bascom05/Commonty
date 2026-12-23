# Testing storage on a device

The client side of storage as the app uses it: `app/device`'s wrapper over
`core/storage`'s client. Written 2026-12-23 against main at 576fb16.

## Summary

The three biggest holes:

1. **Nothing ran two of the app's own steps at once on one device.**
2. **No two-device test went only the app's way.** Tests called `flush()` and
   `sync()` themselves, so late uploads, names listed before their bytes and
   dropped signals did not show.
3. **Shared spaces had no two-device test through the app (pull request #597
   adds one, in `app/org`), and a deleted
   file cannot be got back through it at all:** neither the window nor the
   program commands call storage's `restore` (only `commonty-storage`'s own
   command line does).

The first thing to build, built here: `app/device/src/two_devices.rs`.

## What the tests hold today

| Test | What it asserts |
|------|-----------------|
| `a_save_is_sent_with_no_sync_of_its_own` | The uploader alone gets a save to the other device. |
| `a_file_listed_elsewhere_can_be_opened` | On the app's own `upload_loop`, another device never lists a file it cannot open. |
| `saves_in_one_second_are_taken_in_in_their_order` | What waits in the inbox is applied in the order saved. |
| `a_sync_during_an_upload_loses_nothing`, `..._a_direct_upload_...` | A signal's sync beside a send, or beside an import's, leaves both devices with the file. |
| `what_is_done_between_a_syncs_steps_reaches_both_devices` | Save, delete, send, lock, and lock with a capture and unlock, with a sync's changes taken in and not yet finished. |
| the stories and the walk (The harness) | Quit, lock, offline, recovery and signals: both devices end alike. |

Two pairs have their tests beside the code: a signal during a sync
(`a_signal_during_a_sync_is_taken_once_it_is_over`), and an unlock while a
sync from before the lock still runs (in pull request #593).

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
| 1 | `crash.rs` (every write step), `a_save_during_a_sync_survives_a_quit`, `a_security_counter_never_waits_in_the_inbox` | two saves of one file in the inbox; a quit during an upload, until now |
| 2 | `no_stripe_is_recorded_before_every_piece_is_on_its_box`, `the_cache_keeps_a_bundle_whose_piece_on_a_box_is_short_or_wrong` | anything else that runs between an upload's steps |
| 3 | `offline_devices_keep_both_edits_and_agree`, `merged.rs` (bare client) | through the app, until now |
| 4 | `retention.rs`, `put_get_list_delete_history_restore` | the app offers no way to get a Files file back, so there is nothing to test there |
| 5, 6 | `recovery.rs`, `e2e_recovery.rs`, `e2e_close.rs` | a recovery while a device still has unsent work, until now |
| 7 | `devices.rs`, `first_invite_sign_up_join_approve_ways_in_and_revoke` | |
| 8 | `unlocks_with_the_key_store_and_saves_while_locked` | arrival on a second device, until now |
| 9 | `a_change_on_one_device_is_on_another_within_a_second` | the app's own path: it calls `flush()` and `sync()` itself |
| 10 | `syncs_while_unlocked_when_due_and_boxes_away_do_not_stack` | |
| 11 | `reads_stay_instant_during_a_sync`, `..._an_upload` | |
| 12 | speed checks in storage | on a second device through the app |

The Files drive (branch `files-drive-port`, not on main) has no two-device
test through the app.

Why the faults were missed:

| Fault | The test that should have caught it | Why it did not |
|-------|-------------------------------------|----------------|
| A sync during an upload | `reads_and_saves_never_wait_on_an_upload` | It syncs only after the upload has finished. |
| Save not sent, name before bytes (#465) | `a_change_on_one_device_...within_a_second` | It calls `flush()` and `sync()` itself. |
| A signal during a sync | the same | It never signals a busy client. |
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
  snapshot, with a fake clock.
  <https://github.com/kopia/kopia/tree/master/tests/maintenance_upload_test>
- restic takes an exclusive lock to delete, and fixes the order of writes.
  <https://github.com/restic/restic/blob/master/doc/design.rst>

No published test account of iCloud sync was found.

## 4. What to build, best first

| # | What | Would have caught | Cost | Runs |
|---|------|-------------------|------|------|
| 1 | Two devices driven only as the app drives them: fixed stories and a seeded walk (built) | late sends, names before bytes, inbox order, a sync during an upload | done | every queue run, about 15 s |
| 2 | Something else happening at every pause of the uploader and of a sync. Built: save, overwrite, delete, lock and a signal during a send. Built too: the same between a sync's two steps. The walk has the second as a step, a signal's sync with a save, a delete or an upload between its steps | a sync beside an upload, without knowing to look | under a day left | every queue run, a few seconds |
| 3 | More stories. Built: quit and reopen, an upload cut off by a quit, a new device from the recovery key. Left: shared spaces (the setup is in `app/org`'s `e2e_org.rs`), the Files drive once merged, get back once the app can | unknown | a day each | every queue run |
| 4 | The previous release's client beside today's on one box | this week's old-beside-new faults | several days (building the old release) | on demand |
| 5 | Mutation testing of the sync and upload paths, to find asserts that are missing | missing asserts | a tool, see 5 below | on demand, hours |
| 6 | A Lean model of an upload beside a sync | a sync beside an upload | days | proofs |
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

The walk (`any_order_of_work_...`), which also quits and reopens a device, does 30 steps over two names for each of 4
fixed seeds, then settles and checks: both devices show the same files, every
listed file opens, and no content is gone that nobody replaced or deleted
after seeing it. A failure prints its story and seed. `TWO_SEED=<n>` replays a
seed's choices and `TWO_SEEDS=<k>` runs more; timing inside the box and the
device is real, so a replay is not exact.
