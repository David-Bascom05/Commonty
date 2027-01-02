# Storage implementation and validation status

## Readiness (ret-e, 2026-12-14, afternoon)

storage-retention is rebased on main, and PR #271 is open, not merged.
The first box release (format migrations) waits for David.

Git public plaintext (decided 2026-12-14, David: option 1, purge on going
private). The Nix `git` check (core/git/testing/tests/e2e.rs,
`stock_git_end_to_end`) passes. When a repository goes private and its
encrypted copy is on the boxes (`Client::on_boxes`), the device signs a
purge of `git/pub/<repo>/` and puts it on each box
(core/git/remote/src/repo.rs, `purge_public`, `clean_public`). The box
checks it against the account it holds and removes the live files but the
repository's records, every retained version and their content
(core/storage/store/src/purge.rs; design in git.md, Purging the public
copy, and storage.md, History). Tests:

- `a_signed_purge_removes_the_public_copy_and_its_retained_versions`: the
  copy and older versions go, the record and another repository with the
  same bytes stay; the same purge again is done; an older one is refused; a
  newer one after going public again runs.
- `a_forged_or_unsigned_purge_is_refused_and_removes_nothing`: malformed,
  signed by a stranger, signature not matching, zeroed signature, outside
  `git/pub/<one repository>/`, another owner's space, and a box with no
  account for the owner.
- `a_purge_cut_short_at_any_step_finishes_on_the_next_try_or_poll`: a crash
  after each removal in turn; the next put or the lifecycle poll finishes it.
- `a_purge_older_than_the_repository_going_public_again_is_refused`: the
  box refuses a purge older than the newest public record it holds;
  `a_made_up_public_record_does_not_hold_a_purge_back`: records signed by a
  stranger, with a broken signature, numbered past 2^40 or not records at
  all are ignored.
- ordered.rs (`one_box_away_...`): with the users service ordering the
  private record, box1 purges at once while box2 is away, and box2 on the
  laptop's next request.
- e2e (`stock_git_end_to_end`, no users service): going private with box2
  away, the purge waits, written down; a device that has seen a newer
  record leaves it waiting; the laptop's next request with every box back
  purges both; going private cut
  short between the encrypted write and the purge (no box can take it): the
  repository clones, private, the public copy is kept, and the next run
  purges it; private with box2 away, then public again from the desktop:
  the laptop's older purge is dropped and both boxes keep the public copy.

Known cost, for David: a box cannot read the encrypted copy, so it cannot
check one was written before a purge; a compromised device of the owner can
purge a public repository's history from the boxes. Snapshots taken before
a purge keep the public copy until they expire.

The app's macOS and Windows tests (failing on this branch, passing on
main) had two causes, both on this branch:

- core/storage/net/src/resource.rs reads RAM from /proc/meminfo and took
  1 GiB where there is none, which reserves no 240 MB frame: every request
  to a box server on macOS or Windows was refused (boxes away, EINVAL from
  the closed sockets, net tests past 60 s). Taken at 4 GiB now
  (`a_system_whose_memory_is_not_read_still_takes_a_frame`).
- `capture_existing` flushed a live file through a read-only handle, which
  Windows refuses ("capture existing: Access is denied", found by naming
  each store-write step in its error). `boxes::sync_file` opens it for
  writing there. Directory syncs go through `boxes::sync_dir` (a directory
  on macOS refuses F_FULLFSYNC; Windows cannot open one).

storage-speed-net (a device back after a week away catches up, bound 10 s)
took 60-70 s on this branch. Timing the phone's sync showed it all in
`flush()`'s recovery commit, which ran on every flush and, in that
setup, failed after re-admitting every recovery record ("best-effort
admission needs a reachable pinned bootstrap authority"). A flush that
uploaded, migrated and cleaned nothing, on a device with no version of its
own since its last flush commit, commits nothing now. Only a commit that
left the state protected settles it; a best-effort or failed one is tried
again within the hour and its warning is said on every flush meanwhile
(`a_flush_with_nothing_new_commits_no_recovery_and_never_claims_protection`).
The commit failed because no device but the one that ran `protect-home`
held the owner's home pins: every other device of the owner (the test's
phone, recovered from the key in a fleet with a Worker) had none, so each
of its recovery commits was refused ("needs a reachable pinned bootstrap
authority") and nothing it saved was protected. Pins are now numbered,
signed by a device of the account, put on the boxes and taken by the
owner's other devices at their sync
(`another_device_takes_the_owners_pinned_homes_and_commits_recovery`).
Only pins a current device of the account signed count, and a device
never takes pins numbered below the highest it ever held (a replay). A
revoke, hand-over or take-back first takes the newest pins while their
signer is still accepted, then the device signs them again; pins a device
taken out as hostile signed are set aside for the owner to pin again.
Hostile devices are one set per device, kept for good (`hostile-devices`):
every device the root took out, written down by `refresh_account` the moment
it reads the chain (a take-back that does not extend its chain, or a
root-signed link that drops a device in one that does, as when a box refuses
checkpoints) and by `take_back` before it keeps the new chain.
`resign_home_pins` reads that set and any unhandled take-back marker itself,
so a revoke or hand-over run before the device's next sync cannot sign those
pins again; a hand-over leaves an unhandled take-back marker in place, and a
second take-back adds its devices to the first's (the `devices` tests
`a_revoke_first_after_a_take_back...`, `a_hand_over_first_after...`,
`devices_the_root_took_out_are_hostile_when_the_chain_extends`,
`a_second_take_back_adds_to_the_devices_taken_out`).
Pinning first takes the other devices' pins; once protected, no pins move
or drop a pinned home (the `pins::` and `pin_tests` tests). The phone in storage-speed-net now has
the pins; recovered from the key, it needs protected admission, which the
test's one home cannot give, so its saves wait, by design.

On GitHub's runners the catch-up then took 1 to 13 s by machine (over the
bound on a Xeon 8370C), and grew each week. Tracing the phone's requests
(2026-12-20): every sync worked out every stripe's keep record (a dozen
requests a stripe), the recovery inventory asked every box for every
commit already in the device's journal, and a pending ciphertext
verification batch read pieces for as long as its batch allowed; a box
answers one request at a time, so threads did not help. A sync now signs
keep records only for stripes changed since its last pass (all of them
hourly, or when a box goes or comes back, or the account changes), reads
journaled commits locally, and gives verification a one-second slice
(`a_sync_works_out_keep_records_only_for_what_changed`,
`journaled_commits_are_not_read_from_the_boxes_again`).

Closed accounts (main's #325, merged 2026-12-20): a box notes a close and
counts its 90 days by signed time. With home-loss protection the piece server
erases nothing: the retention service reads the users log and counts for
itself (`closed.rs` `erase_ended`, storage's `closing.rs`), and its root
custodian does so again before the account's snapshots and its own records go
(`close_ended`). An account an admin purged goes the same way.

Homes are fully automatic (David, 2026-12-19): protection takes each box's
home from the homes the boxes work out from what they see of each other
(`homes.rs`, `Client::set_observed_homes`; addresses.md, Homes), never the
Worker's word; a pin (`protect-home`) only overrides a box's observed home.
An app-only owner with boxes in three observed homes gets protected
admission, and once protection is established a fold of those homes makes
saves wait, never best effort
(`observed_homes_give_an_app_only_owner_protected_admission`). Until
protection is established a box's signed home binding follows its observed
home (nothing is promised yet); after it, a changed home is refused until a
migration. Still open: that migration for observed homes that merge or
split after protection is established (addresses.md says protection takes
it as one); today those saves wait. The
statements reach a device through the reach book of the no-ip-homes work;
until that lands, nothing in the app or CLI sets observed homes.

macOS `e2e_mail` (the last macOS failure): the device's list of its box's
`mail/` over the retention socket failed with EINVAL. A diagnostic run
showed it; the cause is the socket's timeout: `DeadlineStream` set a read
timeout before each read, and macOS refuses that (EINVAL) once the peer
answered and closed. The timeout is skipped then (nothing can block)
(`a_peer_that_answered_and_closed_is_still_read`).

The `git` check also builds and runs `commonty-git-box`'s tests, which did
not build (on main either): `Ways` lacked `root_ask` in
core/git/box/src/access.rs. Fixed; that exposed
`ci_logs_and_artifacts_in_storage` failing the same way the e2e did: a
deleted public CI run's outputs stayed retained 90 days (git-box's
releases test the same for release assets). A history purge
(`Purge::sign_history`, `repo::purge_history`), sent when a public
repository's CI run, release, cache or package is deleted, names exactly
the Git LFS part versions dropped (name, digest); the box drops only those,
never a live file's bytes or a record
(`a_history_purge_drops_exactly_the_versions_it_names_and_never_more`,
which replays an old purge after new versions: nothing new goes). This
extends David's decision to deleted public files of a repository that
stays public: those tests (and the product before retention) say a deleted
public output leaves the boxes. Say if that is not wanted.

The `git` check passes on the laptop at b9fa9a55; `storage-boxes` at
106941b0 and `storage-expiry` at f8ca4e98 (later commits change Git and
the purge only).

VM tests at 9e8408d3 and after (the laptop is their gate; GitHub's AMD runners are
advisory):

- `storage-boxes` passed whole on the laptop five times: at eb4ba8ea,
  9e8408d3, a52f5566, 5664ec8c and 3c59c8a8, the code at the head (later
  commits change only this file).
- `storage-expiry` (new) passes on the laptop; see Open for what it still shows.

Before this round, at f1a2ad6e: `storage`, `transport`, `accounts`, `cli`,
`cargo-nix`, `docs-links` and `worker` on GitHub; `storage-disks`,
`storage-retention` and `storage-config` on the laptop; `storage-protected`
on GitHub. In this round, locally: the `core/storage` crates' tests, the
storage Worker's JS tests, clippy `-D warnings` on the storage crates, and
gitleaks over origin/main..HEAD.

Fixed in this round (storage-boxes now runs every subtest):

- The Worker blamed an honest box that had not been given a rebuild yet. A
  second claim of a lease moved its target at once, while its generation
  stayed the last committed one, so a check asked the new target for a
  rebuild it had not received ("a2 failed a storage check: could not prove it
  holds piece 2 ... rebuilt onto it"). The claim's target now becomes the
  lease's target only at the commit. Test: the Worker's `a piece claimed
  again is checked where its last rebuild was committed`.
- The Worker also blamed b2 when a piece was rebuilt onto it twice
  (generations 1 and 2). b2 let the second rebuild go on the owner's record
  that had seen only the first, because the device's newer record had not
  reached b2, and the Worker excuses a dropped rebuild only on a record that
  saw it. A box now keeps a copy rebuilt onto it until a record whose seen
  generation covers it lets it go (`a_record_signed_before_a_second_rebuild_
  does_not_drop_it`). This was the suspected exact-generation cause, but the
  fix belongs on the box: the Worker's rule is right.
- A copy damaged on the disk, whose retained archive is the same damaged
  file, is kept as evidence while a commitment pins it. Repair counted it bad
  every round but left the box listed as its holder, so the piece was never
  rebuilt (the liar turned honest: "bad 2" forever). The box now takes itself
  out of the record and another box rebuilds the piece
  (`a_damaged_copy_a_commitment_pins_leaves_the_record_and_is_rebuilt`).
- A copy let go while a commitment pins it stays readable at its name. The
  box's next round found it good and unlisted and put it back in the record,
  and the round after let it go again ("retained 2" every round). While
  listed, it counted as a second piece of its stripe on that box. A copy the
  owner's record lets go is no longer put back.
- The device's next recovery commit pinned that copy again. The catalog's
  holder list only grows (records from boxes are hints, joined), so a
  retained copy would never expire. A commit now leaves out a copy the
  owner's last keep record lets go, exactly as the box does (kept at a
  higher place whose copy is whole now, by a record that saw the rebuild
  that made the copy).
- Retention reclaimed a commit's envelope while an older commit's pending
  retirement still named it as successor; that retirement could then never
  verify its certificate ("successor commit absent") and the copies the
  older commit pinned stayed for good. A commit envelope now waits until no
  pending retirement names it. The lookup reads an index
  (`.retained-v1/successors`, one entry per successor and predecessor,
  written before the task and removed after it, checked against the task
  it names, built once from older journals), not the whole journal
  (review; tests for O(1) reads with 3000 tasks and both crash orders).
- The owner's keep record kept two pieces of a stripe on one box when that
  box was the highest holder of both; it now keeps a piece on a box holding
  no other piece of the stripe when one has a whole copy
  (`a_keep_record_keeps_each_piece_on_a_box_of_its_own`). A recovery
  re-placement now also writes its stripe record, a keep record keeping
  its placement, and the catalog's stripe.
- `canonical_reference_sweep_yields_and_rechecks_kernel_generation` failed
  on GitHub in 3 of 4 storage runs: ext4 reads a directory in a hash order
  fixed per filesystem, so the alias it writes fell in a part the sweep had
  read on the laptop and in a part still to read on the runners (where the
  sweep finds it: "kept", which the test called a failure). Both orders are
  now tested on purpose; the object stays in both.
- The writer of a2's retained copy, found by logging both device-side
  writers: the protected commit's re-placement wrote piece 0 back to a2
  after the owner's record had let it go, withdrawing its deletion. A
  device now never writes a piece where the owner's keep record lets it
  go: it goes to the kept place, to another candidate (another home first)
  when that place holds another piece, or is left out when the placement
  has it there already (`respect_let_go`, unit-tested); moving pieces off a
  removed box treats such places as taken. A re-placement's keep record
  keeps its placement and the old copies on boxes that do not answer, and
  a commit pins the kept copy in place of a let-go one the catalog's list
  still names.
- Removing a box: placement stays fail-closed (reviewed). A box counts as
  holding a piece of the stripe unless it answers that it has none, so a
  damaged copy kept as evidence, or a box that does not answer, never takes a
  second piece (`a_box_that_may_hold_a_piece_of_the_stripe_never_takes_
  another`). storage-boxes therefore removes the liar box, whose own damaged
  copies take only its own disk.
- The app's macOS build of the storage crate used Linux-only flags
  (`O_PATH`, socket creation flags); they are now Linux-only, with portable
  equivalents elsewhere. The Windows app tests still fail ("Access is
  denied" in device.rs and net.rs tests); not required checks, open below.
- Rebasing on main (a913b883): sign-up takes main's flow (the root made
  when the key is shown, `init_keys_with`), and the extracted proofs'
  SOURCE_REV keeps the branch's re-extraction.
- storage-boxes test fixes: the store is the retention authority's (owner
  check); "whole again" is judged by the records (a damaged pinned copy
  stays on the liar); removed members are read from the server's state dir;
  a name clash (`records`) in the removal subtest; a 30-minute budget now
  that every subtest runs (about 25 minutes on the laptop).
- Flaky tests, root-caused and proven under load (stress-ng on all 16 CPUs
  plus memory and IO; never retried, no timeout loosened):
  - `concurrent_waiters_take_turns_instead_of_spinning`: a cold 6000-entry
    scan outlasts the 2 s admission wait on a starved machine, and the
    listing answers "pending", which a caller asks again. The test unwrapped
    that answer. Reproduced every time at a 5% CPU quota; the test now asks
    again and bounds CPU time, not wall time. 0 failures in 30 runs under
    stress-ng and 30 at 5% CPU.
  - `a_relay_passes_only_when_a_box_of_another_home_reaches_it`: the failures
    (2026-12-13, "transport relay readiness timed out: []") predate d7fed272,
    which asks iroh for a new net report when a loaded host misses the 3 s
    probe window instead of waiting for the 20-26 s timer. 0 failures in 40
    runs alone and 7 full net suites under stress-ng.
- New VM test `storage-expiry`: four boxes in three homes, each with three
  test Roughtime authorities (tests/storage/roughtime.py) that the retention
  policy trusts; a copy repair lets go while a commit pins it is retained,
  then reclaimed once a newer commit supersedes the pin and signed time is
  92 days on. The retention authority's round interval is a test setting
  (`retentionPollEvery`).

Fixed in the round before (ret-e, morning):

- Recovered and joined devices were protected from the start, so every
  one-house fleet's saves stayed pending. Protection is now best effort until
  three independent homes, then permanent. Reaching it adds a protection mark
  to the signed account chain (`PROTECT1`). Boxes, devices and the storage
  Worker accept a device link whose only change is the mark, and refuse
  dropping it. A device takes the state from the mark or from a box's latch,
  and keeps the newest chain it has seen. Until its chain is confirmed (it
  made the chain, or read it with every box answering), a box it cannot ask
  leaves the state unknown, and its saves wait.
- `storage-disks` and `storage-boxes` skipped two steps a recovered device
  takes: syncing after adding the boxes, and pinning each box's home. Both
  tests now assert best-effort status. `storage-protected` is new.
- Repair kept every duplicate that a recovery commitment pins, silently and
  for good. The copy now leaves the stripe record (logged as "retained"); its
  bytes stay until the pin expires.
- Repair treated a holder that did not answer (a timeout) as having lost its
  piece. It rebuilt the copy right away, while the upload was still writing
  it, which left an extra copy: the storage-boxes failure on the slow runner.
  A holder that does not answer is now silent, as a box away is
  (`a_holder_that_does_not_answer_is_silent_not_lost`).
- Also: the retention units' stop is bounded, so a box with a dead disk shuts
  down in 21 s, not 362 s. The transport test's Nix sources now include
  firewall.nft and its rustls dev-dependencies. `ci-windows-full-record`
  evaluates (`lean = false`). rusqlite 0.41 fixes RUSTSEC-2026-0459. The
  retention code is allowed as dead code off Linux, for the Windows and
  macOS app builds, and `photos_add` is gated like its callers.
- Rebasing on main: the protection mark sits beside main's account
  checkpoints. A chain with checkpoints (CTYACCT2) says it in each link's
  kind; a checkpoint link carries it.

Open:

- `git` (the blocker above).
- `storage-expiry` and `storage-boxes` pass on the laptop at b615362c and
  5b1378fa with a new check: once settled, a sync places and writes no
  piece. The churn is gone (one re-placement in the whole expiry run,
  while a1 is away). Its cause: the re-placement placed every piece
  afresh and swapped pieces 1 and 2 between b1 and b2, and each box kept
  its old copy too (a box gives way only to a higher place), so b1 held
  both. It now keeps each piece where a verified copy is and places only
  the missing ones.
- The app's macOS tests now build (the Linux-only flags are gated) and run:
  six fail at f6b36a46 (e2e_mail, two e2e_recovery, three net tests), the
  boxes answering "Invalid argument (os error 22)" or "away": the storage
  engine's directory store has not been run on macOS before. Not required
  checks.
- The app's Windows tests fail ("Access is denied" in device.rs and net.rs
  tests), as they did before this round; they are not required checks.
- VM tests are not a required check yet: they run on GitHub's own runners
  (#311), and `vm-required` becomes required once every test passes on Intel
  and AMD.

## Home-loss protection: what holds (2027-01-01)

Protection is compiled out of releases (`core/storage/store/src/protection.rs`).
This table is what a build with `--features home-loss-protection` does, each
line by a test that was run with it. `one_house.rs`, `house.rs` and
`powercut_device.rs` run over real retention authorities behind their sockets,
with signed time the test sets. "No" means it must be mended before it is
turned on.

| Requirement (storage.md) | Holds | Shown by | Missing |
| --- | --- | --- | --- |
| One home, three boxes: saves and reads go on, any one box off | Yes | `one_house.rs` `three_boxes_in_one_house_save_hold_and_survive_a_box`, `a_box_that_is_off_holds_no_save_back` | |
| A box that never comes back stops neither saves nor the later protection | Yes | `one_house.rs` `a_box_gone_for_good_stops_neither_commits_nor_protection`, `every_box_replaced_over_the_years_leaves_saves_committed`; 20,000 random histories, `no_save_is_best_effort_once_most_witnessed_protection` | an account that has had only one or two boxes depends on the first; shared spaces still depend on every one they began with |
| Deleted data stays 90 days of signed time, in one home too, whoever asks | Yes | `one_house.rs` `nothing_deleted_goes_before_ninety_days_and_then_it_goes` | |
| A closed account's space goes after its 90 days, snapshots too, and nobody else's | Yes | `one_house.rs` `a_closed_accounts_space_is_freed_and_the_others_keep_theirs`, `closing.rs` (cut short at every step), `closed.rs`, `e2e_close.rs`, the custodian's `a_closed_account_holds_no_snapshot_back_once_its_end_and_ninety_days_are_seen` | over ZFS itself in a VM |
| After 90 days its space is free again | Mended here | the same test | purged and thinned versions were named again by every later commit, and a purge with no save after it made no commit: nothing was ever freed |
| More homes come: what is there is protected by itself | Yes, within the hour | `one_house.rs` `two_more_homes_protect_what_was_there_before`; `protection_turned_on.rs` | |
| Many earlier saves come under it a few at a time | Yes | `one_house.rs` `earlier_saves_come_under_the_protection_a_few_at_a_time` | |
| Any one home lost with its boxes and devices: everything comes back | Yes | the same test (each home in turn, recovery key and disks alone); `recovery.rs` `offline_export_…`; core `home_loss.rs` | |
| Never back to best effort | Yes | `recovery.rs` `a_device_that_saw_the_mark_stays_protected_…`, `stale_original_creator_cannot_bootstrap_again_…` | |
| Saves are committed however many there were | Yes | `one_house.rs` `every_save_is_committed_however_many_came_before` (270 saves) | 65,536 commits in 90 days is the most |
| What a save costs stays small | Half | `costs.rs`. 10,000 files: a save takes 1.5 s, 0.4 MB of it the recovery commit for each box | the live catalog goes up whole at each save, as without the protection, and is held 90 days when replaced: 3.3 MB a save on each box at 10,000 files |
| Certificates and old commits go | Yes | `one_house.rs` `a_commits_chunks_and_certificates_go_with_it`: 90 days after the last save a box holds one commit, its certificates and the chunks they name, however many there were | shared spaces' stay |
| A second device's saves are protected | Yes | `second_device.rs` | |
| Homes learned after the first save | Yes | `second_device.rs` `homes_learned_after_the_first_save_protect` | |
| A second box in a home | Yes | `homes_change.rs` | |
| Time evidence goes | No | the same test, measured: some 110 kB and 55 files a save stay on each box for good, the signed times of what it deleted | nothing needs them once the last snapshot from before is released; a rule for that is open |
| A box opens quickly after years | Yes | measured: 0.08 to 0.17 ms after 120 saves and four rounds of clean-up, hardly more than a new one | |
| A sync gives way at any call and loses nothing | Yes | `gives_way.rs`, over boxes that keep retention too (one call in 23 on GitHub, `EVERY=1` for each) | |
| A commit reads little | Yes | `costs.rs` (a restart reads no pack again); `recovery_metadata.rs` `a_box_reads_only_what_is_new_to_a_commit` | |
| The note "already committed" goes before what it no longer covers, flushed | Mended here | `powercut_device.rs` | |
| The owner hears that homes are missing, members do not | Yes | `listed.rs` `one_box_says_the_fleet_is_in_too_few_homes_until_it_is_not`; `worker.test.mjs` `too few homes is mailed …`; `boxes-list.sh` | |
| The clean-up keeps up | Yes | `retention_daemon.rs`, `powercut_purge.rs`; the VM test storage-retention | |

### What is there when it is turned on, off or back

Each by a test of its own:

| What | On, for boxes that stored without it | Back to a release without it, and on again |
| --- | --- | --- |
| Files and saves | They open; the account is protected within the hour (`protection_turned_on.rs`) | They open and saves go on at each step (`protection_going_back.rs`, run by `.github/storage/going_back.sh`) |
| Changes not sent yet | Sent at the next sync (`protection_turned_on.rs`) | Sent by whichever build is there (the same script) |
| Deleted before | Gone, as it was without: only what goes from then on is held | What was held stays on the disk and is destroyed by nobody; nothing new is held until it is on again |
| Closed accounts | The days count again from when the retention service first sees the close, so at most 90 more (`closed.rs`) | The piece server goes by its own note |
| Freed space | Comes after 90 days of signed time (`one_house.rs`) | Held space stays taken until it is on again |
| A full box | Keeps what it has and the save waits until there is room (`one_house.rs` `full_boxes_keep_what_they_have_and_a_save_waits_for_room`) | As without it |

### What it costs

`FILES=n cargo test -p commonty-storage --features home-loss-protection --test
costs -- --nocapture` on a container with four cores, debug build, three boxes
on its own disk: no network time in it. Requests and bytes are all three
boxes' together.

| | 10 files | 1,000 | 10,000 | 1,000,000 |
| --- | --- | --- | --- | --- |
| The first save | 0.44 s, 314 requests, 12.8 MB sent | 0.8 s | 9 s | not measured |
| One more small save | 0.28 s, 273 requests, 43 kB sent, 90 kB read | 0.5 s, 330 requests, 1.3 MB sent | 1.5 s, 640 to 1,400 requests, 10.7 MB sent | about 330 MB of catalog by the same slope |
| Held more after it | 158 kB | 1.3 MB | 10 MB (the replaced catalog, 90 days) | as sent |
| Opening the library | 2.5 ms | | 3 to 17 ms | |

What grows is the list of files, which goes up whole at every save, with the
protection or without; held 90 days it is the space that counts. Lists in
pages (docs/design/paged-lists.md) are what mends it, and a library of a
million files needs them before this is turned on for it.

## Mechanisms

| Requirement | Implementation |
| --- | --- |
| Lose any one home | Owner-pinned physical homes; signed durable receipts bind exact encoded groups, catalogs and keys; admission verifies reconstructability after removing each home. Region diversity is preferred. |
| Bootstrap, then never downgrade | New accounts may operate with persistent best-effort status. Client and authority latches preserve established protection. Reaching protection adds a protection mark to the signed account chain, so a recovered or joined device learns it from the account whichever boxes it reaches, besides any box's latch; a chain that drops the mark never replaces one holding it. An account with no mark and no latch, a recovered one included, is best effort. Unsafe new writes remain pending. |
| Retain deleted and replaced versions | Immutable signed recovery catalogs reference existing encoded payloads; the authority captures versions before publication, and pin ledgers prevent deletion while any retained commitment needs them. |
| Ninety days without override | Durable retirement journals, post-commit challenges, independently signed time bounds, and pure elapsed-time/reclamation predicates. No owner, pressure or local-clock bypass exists. |
| Ordinary writer isolation | Separate retention UID and Unix RPC for storage, mail and Git. Registered store roots are inaccessible to those ordinary service UIDs. |
| Independent filesystem protection | Root-owned ZFS snapshots and holds; replacement requires exact content coverage or completed per-version retirement evidence. Snapshot age cannot authorize removal. The root custodian snapshots and verifies exact dependencies before signing a receipt; its independent inventory also gates protection upgrades. |
| Capacity | Atomic namespace grants and reserve admission exist. **Audit HW-03 found that expired canonical payloads remain allocated and lose user attribution; HW-04/05 found snapshot/accounting amplification.** Logical deletion does not promise immediate free space. |
| Emergency recovery | Read-only ciphertext inspection and credential-authorized plaintext reconstruction from surviving store copies, without account or coordination services. |
| Ongoing verification | Daily ciphertext checks and weekly generated home-loss reconstruction and rotating real-file plaintext samples. Empty/failed samples do not record success; overdue status persists. |
| Mail handoff | Boxes cannot release queued mail merely because two boxes acknowledged it. The unlocked device commits the complete personal recovery state before acknowledging queue handoff. Pending raw mail remains explicitly pending. |
| Shared data | Anonymous namespace recovery uses independent authorization, exact placement certificates, previous-reader continuity for key rotation, and personally archived MLS keys. Final admission requires the same home-loss and retention conditions. |
| CI and release | Extracted-core proofs, the required-check inventory, and the release tools' GitHub gate: nothing is signed unless every required workflow passed on the exact commit (docs/design/repository-ci.md). |

## Validation evidence

Completed validation includes:

- Actual storage/mail extraction, Lean proofs and fresh-kernel theorem replay;
  the source correspondence guard and theorem axiom audit pass.
- Personal recovery (13 checks), shared integration (30 checks, plus final
  sequencing regressions), offline embedded-history recovery, and device/key
  migration. Interrupted upgrades, hidden inventories and failed revalidation
  cannot produce a protected acknowledgement.
- Storage crash injection, seeded fleet simulation, bounded-memory repair,
  lifecycle/time evidence, network integration (40 checks), root custodian
  (8 checks), and retained capture/verified corruption repair (14 checks).
- Real ZFS VMs covering permissions, root-owned receipt keys, synchronous held
  snapshots, retained accounting, reservation exhaustion, restart and migration.
- Updater VM coverage of valid releases, the GitHub gate refusing failed,
  pending and missing checks, rollout and rollback; CLI gate tests, the mail end-to-end test and
  shared Git recovery after the repository founder leaves. The final app
  source also passes compilation with the completed storage changes.
- The catalogue validator. The catalogue was
  complete before the hardware audit; its newly recorded blockers now
  correctly prevent readiness.

These are implementation and validation results, not a production release
certificate. No production rollout or release signing has been performed.

Runtime checks execute because their clocks, randomness and VM behavior are not
all represented as fixed inputs. Only checks with enforced complete dependency
closures and authenticated equivalence evidence are reused; currently this
covers the restricted extraction and proof checks. An unchanged runtime binary
alone does not authorize skipping its validation.

## Hardware audit traceability (all three audits)

The consolidated [hardware audit](storage-hardware-audit.md) numbers the
findings of the retention, network and pipeline audits as HW-01 to HW-18;
[storage-hardware-remediation.md](storage-hardware-remediation.md) records
what changed. Each maps to the checks below and to storage.md's resource
paragraph ("Bounds") unless another section is named. Retention findings are
detailed further in the next section.

| Finding | Regression checks |
| --- | --- |
| HW-01 unchanged saves reread and reconstruct history | `unchanged_admission_performs_no_payload_or_recovery_metadata_io`, `one_small_edit_does_not_reread_the_unchanged_megabyte` (store tests/hardware_resources.rs) |
| HW-02 whole-history materialization | `recovery_paths_hold_bounded_heap_independent_of_history`, `fifty_thousand_bundles_verify_chunk_by_chunk_in_bounded_memory`, `ciphertext_verification_covers_libraries_past_65536_objects`, `fifty_thousand_photo_catalog_is_protected_and_recoverable_after_home_loss` |
| HW-03 expired payload stays allocated | RH-1 below |
| HW-04 snapshots on negative lookups, per-snapshot rereads | RH-4, RH-9 below |
| HW-05 hot paths scan global metadata | RH-3, RH-7, RH-10 below; `admission_waits_for_reconciliation_slices_instead_of_answering_pending`, `concurrent_waiters_take_turns_instead_of_spinning`, `a_file_gone_before_its_owner_is_read_is_not_an_error` |
| HW-06 authorities outside the memory budget | `retention.py` "storage helpers share one bounded memory and task budget"; `authority_workers_fit_the_effective_memory_budget` |
| HW-07 no shared frame admission | `deployed_cgroup_and_ram_both_bound_admission_without_unsafe_minimum`, `partial_frames_are_admitted_before_read_and_expire_without_disk_work`, `cancelling_a_connection_does_not_release_running_disk_work_budget`, `a_busy_server_queues_frames_instead_of_dropping_them`, `past_the_wait_a_busy_server_says_busy`, `a_saturated_budget_elsewhere_does_not_refuse_this_server` |
| HW-08 envelope larger than the frame; unpaged listings | `oversized_catalog_is_refused_before_sealing_expansion`, `signed_remote_inventory_pages_are_exclusive_and_complete`, `small_inline_limit_drives_every_list_through_chunks`, `large_catalog_is_admitted_with_chunk_pins_on_independent_homes` |
| HW-09 root lock over scans, ZFS and time | RH-5, RH-14 below |
| HW-10 shared maintenance rewrites healthy content | `shared_maintenance_and_range_reads_have_bounded_io` |
| HW-11 repair decodes before its budget | `throttled_repair_does_not_fetch_or_decode_piece_payloads` |
| HW-12 nonce cache grows past its maximum | `full_cache_refuses_new_work_without_forgetting_live_replays` |
| HW-13 whole-payload copies in transport | none: copies are bounded by admission reservations (HW-07); no copy-count check exists |
| HW-14 bundle and erasure buffer amplification | `full_stripe_padding_cannot_amplify_a_one_byte_bundle`, `high_parity_ratio_is_refused_before_gigabyte_allocation`, `malformed_signed_ratio_cannot_overflow_a_worker`, `encrypted_outbox_streams_bounded_chunks_binds_order_and_cleans_unpublished_data` |
| HW-15 per-disk polling, buckets and full restart scrub | `one_daemon_shares_repair_state_and_separate_daemons_do_not`, `disks_polling_the_same_peer_share_one_request`, `repair_keeps_to_its_bytes_per_second`, `scrub_batches_resume_after_daemon_restart_and_report_pending` |
| HW-16 failed verification due every sync | `failed_verification_is_visible_without_retrying_each_sync`, `ciphertext_scrub_resumes_without_reporting_partial_success`, `shared_scrub_and_plaintext_checks_resume_with_signed_bounded_work` |
| HW-17 no compaction lifecycle | RH-13 below |
| HW-18 duplicate degraded reconstruction, whole-chunk ranges | `concurrent_degraded_reads_reconstruct_a_bundle_once`, `a_shared_file_range_reads_only_its_chunks` |

## Retention audit traceability

Each finding of the [retention hardware audit](audit-retention-hardware.md)
(RH), plus the root path finding raised after it, maps to its regression
check and the specification it serves. "Protocol" is
[storage-retention-protocol.md](../design/storage-retention-protocol.md);
"OS" is [storage.md, OS enforcement](../design/storage.md#os-enforcement-of-retention);
"Bounds" is the resource paragraph at the end of storage.md. Unit tests are
in `core/storage/store/src` unless a path is given; `retention.py` is the
`storage-retention` ZFS VM test.

| Finding | Regression check | Spec |
| --- | --- | --- |
| RH-1 P1 expiry leaves the canonical payload inode allocated and charged as system | `expiry_frees_the_payload_inode_and_its_charge` (no link to the inode remains anywhere in the store; owner charge 0; not moved to system), `authorized_expiry_reclaims_canonical_only_after_last_name`, `canonical_gc_preserves_payload_when_reference_directory_cannot_be_read`, `canonical_reference_sweep_yields_and_rechecks_kernel_generation`, `unrelated_writes_do_not_restart_canonical_sweep`, `moved_fallback_alias_invalidates_canonical_sweep`, `notification_overflow_invalidates_canonical_sweep` | Protocol, physical reclamation |
| RH-2 P2 identical write reads the payload six times | `identical_put_reads_the_payload_once` (per-thread read bytes below one payload plus 64 KiB) | Bounds |
| RH-3 P2 every pin lookup reads every ledger | `pin_lookup_reads_do_not_grow_with_unrelated_ledgers` (300 unrelated ledgers add under 32 KiB), `stale_reference_index_rebuild_is_bounded_and_atomic`, `independent_pin_audit_yields_and_invalidates_changed_sources`, `omitted_accelerator_reference_cannot_authorize_deletion` | Protocol, physical reclamation; Bounds |
| RH-4 P1 negative expiry lookups and repeated receipts create held snapshots | `retention.py` "root custodian signs only after held snapshot coverage": snapshot list unchanged after repeated receipts and unsuccessful expiry queries, personal and shared | Protocol, physical reclamation; OS |
| RH-5 P1 root lock spans signed-time network waits and maintenance | `time_needed_under_the_root_lock_is_queued_not_collected` (net, custodian), `root_scheduling_cookies_visit_bounded_pages_and_cycle_without_full_scan`, `snapshot_clock_reset_resumes_bounded_pages_before_release` | Protocol, time evidence |
| RH-6 P1 every root request rescans and rewrites global accounting | `only_successful_mutations_publish_accounting_and_publication_never_fails_them` (net, custodian) | Bounds |
| RH-7 P1 write admission scans the whole store under the admission lock | `admission_after_a_small_write_does_not_rescan_history` (fewer than 64 index updates after 680 entries), `cold_inventory_reconciliation_yields_and_resumes_without_exposing_partial_totals`, `incremental_accounting_matches_inode_walk_after_alias_replacement_and_removal`, `authority_serializes_capacity_promises_and_refuses_reserve_consumption` | Protocol, capacity; Bounds |
| RH-8 P1 frames and full-file responses exceed memory budgets | `bodyless_rpc_refuses_an_announced_payload_before_waiting_for_its_bytes`, `oversized_frame_is_rejected_from_its_prefix_without_reading_a_body`, `json_serialization_stops_before_materializing_an_oversized_request`, `authority_workers_fit_the_effective_memory_budget`; slice and memory settings asserted in `retention.py` | Bounds |
| RH-9 P1 every old-snapshot release scrubs all retained payload | `snapshot_validation_streams_and_reuses_only_immutable_replacement_checks`, `immutable_checkpoint_resumes_and_rejects_tamper_or_changed_binding`, `root_source_audit_resumes_authenticated_directory_cookie_after_restart`, `root_source_audit_rejects_tampering_and_invalidates_changed_publication` (net, custodian) | OS; Bounds |
| RH-10 P2 snapshot accounting reads payloads for sizes | `retained_sizes_come_from_metadata_not_payload_reads`; each held snapshot is listed once per GUID: `held_snapshot_sizes_are_listed_once_and_pruned_with_the_snapshot`, `unreadable_or_oversized_size_caches_fall_back_to_listing` (net, snapshots) | Bounds |
| RH-11 P2 whole-history vectors per old snapshot and per pass | `root_source_audit_resumes_authenticated_directory_cookie_after_restart`, `immutable_pin_audit_checkpoint_is_root_authenticated_and_resumes_after_restart`, `authenticated_pin_checkpoint_resumes_exact_directory_cookie_and_scope` | Bounds |
| RH-12 P2 a signed-time quorum per obligation per pass | `scheduled_passes_bound_and_defer_signed_time_requests` (at most three requests a pass, none again for anchored obligations) | Protocol, time evidence |
| RH-13 P2 unbounded metadata history | `retired_dependency_compaction_preserves_exact_membership_and_rejects_loss`, `removed_ledgers_release_owner_rows_and_compaction_budget_is_checked` | Bounds |
| RH-14 P2 ZFS commands without deadline or output bound | `stalled_or_verbose_commands_are_killed_and_fail_closed` (net, snapshots) | OS |
| RH-15 P2 startup capture walks the whole store | `interrupted_legacy_capture_resumes_after_its_last_checkpoint` (boxes.rs: lexical walk, cursor every 256 names, no walk once finished), `values_from_an_old_writer_after_bootstrap_are_captured_before_mutation` | Bounds |
| RH-16 P2 one root connection can stall the custodian | `progress_does_not_extend_the_request_deadline`, `a_full_accept_backlog_is_refused_without_a_blocking_connect` (coverage.rs) | Bounds |
| Root writes through daemon-planted symlinks (found 2026-12-13): proofs were written with path-based rename and chmod under the retention UID's tree | `planted_symlinks_never_redirect_root_writes_reads_or_modes` (net, rootfs), `planted_symlinks_in_the_daemon_tree_never_redirect_root_proofs` (net, custodian), `strict_walk_refuses_symlinks_anywhere_on_the_path`, `strict_listing_exists_and_remove_use_the_walked_descriptor` (nofollow.rs) | OS |

Remaining gaps, stated rather than closed:

- RH-15: the legacy capture resumes from its checkpoint, but the daemon
  still does not serve until it finishes. Only stores written before
  retention existed take this path.
- RH-13: retirement tombstones, signed proofs and root dependency
  membership persist after envelope compaction. Byte reserves do not budget
  inodes.
- Root never resolves a path in a daemon-owned tree itself: writes, mode
  changes and removals go through `retention/rootfs.rs`, and once the
  custodian, its migration or the snapshot job starts, the storage library's
  file and directory opens walk from / with O_NOFOLLOW (`nofollow.rs`).
  Listings come from the walked directory descriptor, entry metadata is
  taken relative to it without following, and existence checks and removals
  use the strictly walked parent.
- The live store is still listed once per snapshot maintenance run to find
  which snapshot-held versions are still live.
- Resolved by retention-b and retention-c: the process-wide frame budget that
  dropped streams (per-server budgets, bounded wait, explicit busy), and the
  net suite's load failures (see the retention-c notes below). Repair state
  and peer observations are per daemon (`one_daemon_shares_repair_state_and_separate_daemons_do_not`).
- A box that stores needs 2 GiB of memory (storage.md, Bounded hardware work).
  The capability rule withholds storage below it (`storage-config` check), and
  a box running below it anyway answers unavailable and alerts
  (`a_box_below_the_memory_floor_answers_unavailable_instead_of_exiting`).
- No HDD latency, peak RSS under mixed load or large-history throughput has
  been measured on real ZFS; the bounds above are counts, not SLOs.

## Handoff (retention-a, 2026-12-14)

Superseded by the readiness summary at the top: every item it left to run or
fix is done or listed there as open.

## Explicit assumptions and deferred work

- Physical home labels are trusted owner enrollment facts, not server claims.
  The guarantee assumes at most one home lost before repair; it is not protection
  against simultaneous destruction of all homes or the owner's sole credentials.
- Signed time assumes independent pinned operators, at most the configured number
  of dishonest operators, authentic error bounds from an honest operator, and
  secure signatures/randomness. Unavailable evidence holds data and consumes space.
- Operating-system isolation assumes the trusted kernel, root custodian and its
  persistent state. An ordinary storage release cannot become that authority.
  Independent snapshots must cover acknowledged data before durable admission;
  periodic snapshots alone do not establish this property.
- Fleet-public reference files such as the planet map remain outside account
  recovery: the existing Public fleet files specification explicitly prohibits
  member-authored data in that namespace. User files, including shared user
  content and Git repositories, are within the recovery requirements.
- Exact cross-user attribution of shared content and the contribution-to-entitlement
  allocation policy remain deferred by the design. Local physical reservations
  cannot overpromise capacity under that deferral.
- Release trust pins require explicit provisioning. Empty policy blocks updates.
  Test authority keys are fixtures only. Changing established release or time
  trust needs a separately validated non-shortening migration.
- Platform-specific enforcement and performance must be validated for the actual
  supported deployment. A Linux VM result does not establish Windows/macOS
  filesystem isolation or throughput on large existing stores.

A network-connected device protects with the homes the boxes observed; a pin
overrides one box's home when the owner knows better. Boxes in the same physical
home must use the same home label; region labels express a placement preference.

```sh
commonty-storage --dir /path/to/device protect-home BOX REGION HOME
commonty-storage --dir /path/to/device protect
```

One-home operation remains best effort. `protect` cannot turn insufficient
independent capacity into a guarantee, and cannot weaken an established policy.

Raw inspection remains available for diagnostics:

```sh
commonty-storage retained /path/to/box-store list
commonty-storage retained /path/to/box-store export <storage-name> <digest> /outside/source/blob
```

These inspection commands export encrypted blobs. The `accounts` package also
provides the independent plaintext recovery command:

```sh
commonty-recover --recovery-file /secure/recovery-key \
  --disk /mnt/surviving-store-one --disk /mnt/surviving-store-two \
  --out /restore/new-directory
```

Use `--recovery-file -` to read credentials from standard input. The command
restores personal versions and shared content using the recovered MLS key
archives. It follows original signed catalogs embedded inside successor
commitments, even when the successor's own catalog omits those versions.
The destination must be new and outside all source stores. Neither inspection
nor plaintext recovery opens the surviving sources for mutation.

## Retention-b changes (2026-12-13)

- Shared root checkpoints count only when an account device signed them.
  Personal auxiliary archives from holders enter a snapshot only when a manifest
  signed by an account device names their exact digest. Entry names are flat.
- Shared authority challenges are writes, one random slot per caller (64 per
  namespace). Authorization consumes only the challenge its own gate names.
- Shared coverage uses a one-pass successor index instead of a scan per entry.
- Requirements, placement groups and receipt pins past 1 MiB travel as chunk
  lists (protocol: Chunked requirement, placement and pin lists). Verifying
  50,000 bundles holds about 1.3 MiB (`tests/large_requirements.rs`). The 50,000-photo
  catalog test (`tests/large_catalog.rs`) commits 5 MiB of chunked metadata.
- Fleet polling from several disks shares one request per peer.
- The ciphertext verification plan is streamed; no object cap (75,000 pieces
  verified in a unit test).
- Small-file saves log only their new chunks, not the open bundle's whole
  chunk list: 50,000 puts take 2 s with 3 catalog saves (was minutes).
- Direct storage servers admit frames against their own budget; one
  process-wide budget let parallel servers refuse each other's frames. A
  request that finds its box full now waits unread for up to 10 s, then
  hears an explicit `busy` that callers retry for up to 60 s; a dropped
  stream used to read as a missing piece (`NotEnoughPieces` in the net
  suite under load). Relay messages already received are answered `busy`.
- `tests/recovery_memory.rs` bounds the heap of commit, offline recovery,
  ciphertext and plaintext verification.

Open items:

- Commit and offline-recovery heap grow with history because the catalog
  keeps every version and bundle, and each signed envelope carries three
  sealed hex copies of it (152 KB at 24 edits of one file). Peaks stay near
  7x and 4x the largest envelope; `tests/recovery_memory.rs` holds them to 9x
  and 6x. Signing no longer clones the envelope. Shrinking the envelope itself
  (raw bytes instead of hex, one sealed catalog plus sealed keys) is a format
  change left for review.
- Client list chunks for certificates sit outside the record metadata set,
  so the local cache collector drops them; they are refetched from holders.
- Retention-c (2026-12-13), the net suite under parallel load. Root causes:
  - `files_survive_a_box_going_away_and_coming_back` "nothing rebuilt": the
    second reader's sync runs the device's recovery commit. That commit
    re-places bundles that no longer survive a home loss
    (`recovery_client`, retained placement), so under load the device
    sometimes restored the gone box's pieces before the boxes' repair ran,
    and the repair then had nothing to do. This is correct behaviour. The
    test now requires repair to rebuild what is still missing when it runs
    (a dump of holdings and stripe holders is printed on failure). Each World
    also draws its own box keys: fixed `key(10+i)` keys let a test run in
    another process on the same machine answer at a reused port.
  - Relay readiness past 20 s: `home_relay_status` was empty, meaning no
    home relay had been chosen. The net report after the relay was added
    missed its probe window, and iroh retries only on its 20-26 s timer.
    `IrohTransport::online` now asks for a new report each round while no
    home relay is chosen.
  - "accounting reconciliation pending": admission and listing answered the
    25 ms slice's WouldBlock. Fixed on retention-a (per-daemon peer cache and
    throttle, admission and `list_page` wait up to 10 s, and every slice
    advances at least one entry).
- Commit pins travel as chunks past the inline limit
  (`PieceStore::commit_recovery_listed`, wire op 26, retention RPC
  `CommitListed`). Before this, the authority's 1 MiB RPC header refused
  inline lists from roughly 5,000 bundles. The box server also refused
  personal commits that pin metadata chunks (`recovery/metadata/`). That
  path is now allowed, and `a_device_commits_recovery_over_the_network_inline_and_chunked`
  covers it. At 200,000 bundles (`net/tests/large_commit.rs`) the client peaks
  near 3 MB and admission near 114 MB, the authority's whole pin ledger
  (rows, JSON and index), about 4.75 times the 24 MB list. The bound is 6 times.
- Shared envelopes and certificates chunk their requirements, placements and
  receipt pins (`shared_recovery::tests::a_large_shared_library_travels_as_chunks`,
  20,000 groups). Shared verification reads these lists whole into memory.
- The two caps are gone (retention-d, 2026-12-13, David's rule in
  storage.md, "Authoritative state and caches"). The pin ledger is format 2:
  a manifest plus sorted, content-addressed pages (`paged.rs`,
  `pin_ledger.rs`); the root custodian's commitments page their dependencies
  and retired membership alike. Both migrate from format 1 at start, one
  atomic record at a time (`migration_survives_a_crash_at_every_step_and_is_idempotent`,
  `format_one_root_commitments_migrate_once_and_keep_every_obligation`).
  Accounting is a disposable SQLite cache in the process's private cache
  directory, fed by the store's own writes (`note_change`) and a slow paged
  walk, with no kernel watch per directory and no entry cap
  (`an_out_of_band_change_is_picked_up_by_the_next_pass`). Scale tests run in
  release with `--ignored`: `scale_pins.rs` (1,000,000 pins written,
  reopened, looked up, audited and streamed, plus a 300,000-pin format 1
  migration) and `scale_usage.rs` (1,000,000 entries in 500,000 name
  directories), each held under 64 MB of heap with time bounds.
- Found on the way and fixed: for a chunked receipt (pins past the 1 MiB
  inline limit) the custodian saved the commitment with no dependencies and
  verified and reset clocks for the inline list only, which was empty. It now
  reads the snapshot's ledger
  (`a_chunked_receipt_records_every_dependency_from_the_snapshot_ledger`).
- The outbox's SQLite index was the only record of queued `.stream`
  intents. It is now rebuilt from the staged sources and intent files at app
  start (`a_lost_index_is_rebuilt_from_staged_sources_and_intents`).
- retention-f (David, 2026-12-14): SQLite only for the usage cache. The
  reference indexes (`reference_index.rs`) and the outbox index
  (`paged_set.rs`) are levels of `paged.rs` trees under a small root; a
  change is a new level, and levels merge when the newer one reaches half
  the older one (`levels_merge_and_agree_with_a_model`,
  `a_changing_set_agrees_with_a_model_and_walks_in_order`). A pin lookup
  reads a page per tree level, a few 128 KiB pages at most, where SQLite
  read 4 KiB pages; `pin_lookup_reads_do_not_grow_with_unrelated_ledgers`
  now bounds that by pages rather than by SQLite's page size. A rebuild
  sorts in bounded runs (`a_ledger_of_many_names_is_sorted_in_bounded_runs`);
  the stale-index reconcile builds a `next` root beside the live one and
  publishes it with one rename. Old `.sqlite` index files are removed on
  first open. References to a name stream (`each_reference`), with no cap:
  `scale_pins.rs` streams one name's 1,000,000 references in bounded heap,
  and a ledger id over 256 bytes is refused as it is read.
