# What must be true so that no file is lost

For device backups (device-backups.md), the Commonty folder
(files-drive.md) and restores (storage.md, Emergency recovery). Each promise
is said twice: as a person would say it, then exactly. Below it, what it
rests on and what stands behind it today. Written 2026-12-26 from the code,
not from the other pages.

How far a promise is backed:

- **Proved, code**: a theorem about the Rust itself (`proofs/code`), and the
  running program calls that Rust.
- **Proved, unused**: a theorem about Rust that the running program does not
  call. It protects nobody until it does.
- **Proved, model**: a theorem about a description of the system
  (`proofs/model`). The code can still differ from the description.
- **Tested**: a test fails when it is broken; the test is named.
- **Nothing**.

"On its branch" means not in main: backups on `device-backups-b7`, the
writable folder on `files-drive-stage`, its simulator on
`storage-sim-on-stage`.

## What we assume

These are not proved. If one is false, a file can be lost and no theorem here
is wrong. Nothing else may be assumed without being added to this list.

| | We assume | Used by |
| --- | --- | --- |
| A1 | **The cryptography does what it claims**: nobody forges a signature, no two contents share a fingerprint, only the key opens a seal | e, j, l |
| A2 | **A disk keeps what a completed sync wrote**, through a power cut | a, d, j |
| A3 | **No more pieces of one stripe are lost than its parity covers.** A box that lies or answers wrongly counts as a lost piece | e, i, j, l |
| A4 | **The operating system tells us truly what a program did**: which file it opened, wrote, renamed, closed | a, b, c, e |
| A5 | **The owner still has a device or the recovery key** | l |
| A6 | **Random numbers do not repeat**: a new device's number and a new key are new | h, m |
| A7 | **A clock is right to within a stated margin.** Only the promises that name a number of days may use this, and a wrong clock may make them keep longer, never shorter, wherever that can be arranged | i |
| A8 | **A box that is up answers in the end.** Only for "in the end uploaded", never for "not lost" | k |

A1 to A5 were asked for. A6 was already used silently by the proofs of
syncing (`IdsUnique`). A7 is behind every "30 days". A8 is the only kind of
assumption under which anything can be promised to *finish*.

We also trust the tools: Lean's kernel, Charon and Aeneas (Rust to Lean), the
Rust compiler, and a processor and memory that compute correctly.

## Two words that carry the promises

- **Saved** is said when the app shows "saved", when `fsync` answers in the
  folder, or when the app's save call returns. A program that only closes its
  file has not been told that it is safe from a power cut, on any system. After
  a power cut such a file is the old one or the new one, whole; which of them is
  not promised.
- **Seen**: a version was seen when the person's program opened it, or when the
  folder or screen that they acted on showed it. A version that arrived
  after that was not seen, even if the newest list has it.

## The promises

### a. What was saved is there

A save that was reported as done survives a crash at any moment, whole. You
find the old file or the new one, never half of each and never an empty one.

*Exactly:* for every save S reported done and every crash point after it, the
state after reopening holds S's version with exactly its bytes. For a crash
during a save, the file's newest version is the one before or the one after.

- Rests on A2, A4.
- Own files in storage: tested, a crash at every write step
  (`a_crash_at_any_write_step_corrupts_nothing`, `a_crash_mid_append_loses_nothing_saved_before`),
  a refused write (`failed_saves.rs`). A box: a power cut at every moment
  (`powercut.rs`). Apps' texts: `a_kill_at_any_moment_loses_nothing_that_was_kept`.
- The writable folder: tested on its branch, by the simulator's crashes. No
  power-cut test of the sealed file that holds a change before it is stored.
- Proved: nothing.

### b. Nothing goes that you had not seen

If another device saved a newer version, your save, rename or deletion never
takes its place. Both are kept, side by side.

*Exactly:* every change carries the version it was based on. If that is not
the file's current version when the change is made, the current version is
still listed afterwards, under its name or a conflict name.

- Rests on A4.
- A version once received is shown or in history whatever arrives after it:
  proved, model (`keep_both`, `concurrent_saves_both_shown`).
- The list shows every version that nothing replaced, each once: proved, code
  (`index.listing_spec`).
- That a change is based on the right version: tested for storage calls
  (`a_save_on_an_old_version_is_a_conflict_never_an_overwrite`,
  `an_edit_made_elsewhere_during_a_rename_is_kept`).
- What the folder asks of storage names the version seen: tested
  (`core/storage/store/tests/seen.rs`).
- **The writable folder is not in main.** On its branch
  (`claude/drive-stage-rule`) the simulator finds no history that breaks this,
  in 640,000. It does not ship before its parts are here and fresh histories pass.

### c. A rename never loses a file

At every moment the file is under its old name or its new one. That holds for
folders, for files that swap names, and for a circle of names.

*Exactly:* for a set of moves made as one change, every crash point leaves
either all the old names or all the new ones, and every version listed before
is listed after, under one of the two. Where a store can only move file by
file (a shared space), each file on its own keeps this.

- Rests on a, b.
- Tested: `a_crash_at_any_step_of_a_rename_leaves_one_name`,
  `a_folder_renames_in_one_commit`, `a_rename_told_as_failed_leaves_both_names_as_they_were`;
  circles only in the simulator, on its branch.
- Proved: nothing. There is no model of a rename.

### d. Asked twice, done once

When the answer to a call is lost and the call is made again, the result is
the same as if it had been made once.

*Exactly:* for every call c and state s, doing c, losing the answer, and doing
c again gives the same listed files, with the same bytes, as doing c once. If
someone else's change came between, that change is kept (b).

- Rests on a, b.
- Saves: tested (`the_same_save_given_twice_is_one_version`,
  `a_file_made_again_after_it_was_deleted_is_there`).
- Renames and deletions in the folder: tested by the simulator, on its branch.
  One that was sent and not answered is forgotten at a restart: not built.
- Proved: nothing.

### e. A read is right, or it is an error

You get the exact bytes of one version, or an error. Never zeros, never a
mix, never another file's bytes. A folder that is locked, offline or not yet
loaded never looks empty, because a sync tool would take that for a deletion.

*Exactly:* a read that returns n bytes at offset o returns bytes o to o+n of
one version's content, and for one open file always the same version. A
listing is the complete list of one moment, or an error.

- Rests on A1, A3, A4.
- Whatever boxes send, a stripe that is accepted is the real one: proved, model
  (`read_correct`, `read_verified`). An altered piece or chunk is refused:
  tested (`one_box_bad_piece_falls_back`, `kept_chunk_tampered_is_refused`).
- The folder to read: tested (`a_file_open_when_it_is_replaced_goes_on_as_it_was`,
  `a_read_that_meets_the_lock_gives_nothing`,
  `a_box_that_does_not_answer_holds_up_no_listing`).
- Reading a file that is half changed here and half stored: on its branch,
  tested. Windows' placeholders: nothing has been run on Windows here.

### f. Making room removes no only copy

When the device needs room it drops only what it can fetch again. Never a
change not yet sent, a file you chose to keep here, or a file that is open.

*Exactly:* the set to evict contains no file that is pinned, open or unsent,
and every file in it has all its chunks Stored. This holds at the moment of
removal, not only when the set was chosen.

- Rests on A3, A4.
- The choice is one pure function: tested (`eviction_respects_pins`), on its
  branch. That nothing changes between the choice and the removal: nothing.
- Proved: nothing. Main has no such cache: its folder writes nothing to disk.

### g. Two files never become one

Names that a system takes for the same (`Report.pdf` and `report.pdf`, two
spellings of an accented letter, names Windows reserves, names cut short) stay
two files.

*Exactly:* in one folder the shown names are different under the system's own
comparison, and each shown name leads back to the one stored name it stands
for. A restore onto such a system keeps this too.

- Rests on A4, for the system's comparison.
- Shown names: tested, on its branch (`settle_is_reversible_on_every_system`,
  `case_clashes_settle_in_stored_order`). Two gaps, found by reading: our
  comparison is not Windows' own table (it uses lower case, NTFS upper case,
  which differ for a few letters such as ς and σ), and Unicode's two forms are
  not compared for macOS.
- Restores: tested, on an NTFS image that ignores case and in the rule itself
  (`two_names_a_real_disk_takes_for_one_come_back_as_two_files`,
  `two_names_the_disk_takes_for_one_stay_two_files`). The disk is asked, so no
  table of ours has to match its own.
- Conflict names: what one looks like is proved, code
  (`index.conflict_name_spec`); that no two are alike is by construction
  (`Client::named`), not proved.

### h. All devices agree

Devices that have received the same changes show the same files. Every change
is shown, kept as a named conflict, or kept as an earlier version.

*Exactly:* the list of files is a function of the set of changes received,
whatever their order or repetition. Every version in the set is current, a
conflict or history, until i lets it go.

- Rests on A6, m.
- Proved, model (`converge_view`, `keep_both_unless_purged`). Merging in
  Rust: proved, unused (`index.merge_union`); the program merges with a faster
  list (`pieces.rs`) that a test compares with the proved one.

### i. Deleted is not gone, and cleanup takes nothing that is needed

A deleted file or backup can be brought back for its stated time. Cleanup
never removes a piece that a file, an earlier version, a backup or an upload
still under way needs.

*Exactly:* cleanup frees a chunk only if no kept version, no listed or recently
deleted backup and no live upload on any device names it, at the moment of
freeing. Something deleted at time t is kept at least until t plus the stated
time, measured from when cleanup's own side first knew of the deletion. An
upload that nothing touched for 14 days no longer counts as live, and must
then be refused rather than committed with chunks missing.

- Rests on A3. For backups A7 is only this: the clock of the device that lets
  go is put right at most once while a deletion waits.
- Files: proved, model (`GC.sweep_safe`). With backups: proved, model
  (`BackupGC.sweep_safe`, `recently_deleted_restorable`).
- In the code, three steps of it are proved and used: what is live is what is
  named or pinned (`gc.live_set_union`), a bundle goes only if no live chunk is
  in it (`gc.bundle_fate_delete_iff`), and a deleted backup is let go only after
  30 true days (`waiting.over_thirty_days`) and 30 days past its own date
  (`waiting.goes_spec`). Collecting what is named, waiting
  for the other devices, and checking that moved chunks have arrived are not
  proved. The models have one cleanup and one list, not two devices that mark
  and answer. `gc::deletable` is proved, unused.
- What thinning keeps by its rule: proved, code (`history.thin_keeps`). What
  that means for a deleted file has not been stated as a theorem.
- Tested: `cleanup_keeps_chunks_of_every_backup` (random histories on two
  devices, with a clock that is wrong and put right).
- Cleanup of files runs only from the storage command today, never from the app,
  so what a member deletes does not come free by itself.

### j. A backup is whole, and a restore is exact

A backup is listed only when all of it is stored. A restore gives back exactly
the bytes that were saved. It writes only where you said. Damage is told.

*Exactly:* a listed backup's chunk list equals the chunks its trees and images
name, and each is Stored. A restore's output equals the source as it was read.
Every path written is below the target after links are followed, and every disk
written is the one whose identity was confirmed. Anything that could not be
read or written is named in the result, and a result with such a name is not
called complete.

- Rests on A1, A2, A3.
- All on its branch, and tested: `backup_not_listed_until_stored`,
  `readback_detects_missing_piece`, `restore_refuses_altered_chunk`, each
  filesystem restored and checked with its own tools (`filesystems.rs`).
- A disk goes only if the backup holds what is on it now
  (`a_disk_written_to_since_its_backup_gets_no_permit`). Between that check and
  the erase only the disk's edges and each partition's start are looked at again.
- Of a whole disk every byte counts that is not free space, also those outside
  every partition: they are in the backup
  (`a_whole_disk_comes_back_the_same_on_a_used_one`), and without them there is no
  permit to erase (`bytes_outside_every_partition_count_for_the_erase_permit`).
- What a backup of folders never had is in its own record, with the reason
  (`a_chosen_folder_that_is_gone_is_named_in_the_backup`). A file changed within
  one tick of the clock as it was backed up is read again the next time
  (`a_file_written_while_the_backup_ran_is_read_again`).
- Names that climb out are refused (`restore_never_escapes_target`), and nothing
  is written through a link (`a_link_that_stands_there_is_never_written_through`).
- `restore_refuses_unconfirmed_disk` is named in the design and does not exist
  on that branch.
- A file put back "where it was" never replaces the one that stands there: that
  one is kept beside it (`beside_touches_nothing_and_back_keeps_what_stood_there`,
  `a_folder_put_back_keeps_every_file_that_changed`).
- Proved: nothing. Whole computers on Windows: the reader of a live disk (VSS)
  is not written, on any branch.

### k. No room is said before "saved"

A full disk, a full account or a service that refuses is told before a save is
called done. After that, every change is uploaded in the end or shown as stuck.

*Exactly:* two promises. (1) No save is reported done unless its bytes are on
this device's disk. (2) Every saved change is at each moment Stored, waiting
and shown as waiting, or refused and shown with the reason. If boxes with room
stay reachable, waiting ends (A8).

- (1) rests on A2. Tested: `a_save_told_as_failed_is_not_there`,
  `a_full_or_failing_disk_loses_nothing_answered`.
- (2) Tested in part, on its branch (waits grow, a message after five
  minutes). A service with a budget of calls is not in the simulator.
- Proved: nothing.

### l. The recovery key alone brings everything back

While the app says that protection is met, any one home can burn down with
every device in it, and the recovery key alone brings back every file that was
protected.

*Exactly:* if protection is reported as met for a state, then for every home,
the pieces, catalogs and sealed keys outside it are enough to rebuild that
state from the recovery key. Changes shown as still waiting (k) are not in it.

- Rests on A1, A3, A5.
- Pieces survive the loss of a home: proved, code (`durable.survives_home_loss_spec`),
  for one stripe, given true facts about where the pieces are.
- The key reaches every key: proved, model (`recover_all`, `recovery_reaches_all`).
- Tested with protection built in: `offline_export_needs_only_recovery_key_and_surviving_disks_and_never_mutates_sources`.
- **Protection is off in releases** (`protection::ON`), so no release makes
  this promise. The present sample check (`verify_recovery_sample`) opens files
  with an unlocked device's keys, from recovery commits that an off build never
  makes: "Test my recovery" cannot be a button on top of it.

### m. No two devices are ever the same one

A computer brought back from a backup, or copied, never goes on under the
number of the one it came from. (Added: h is false without it.)

*Exactly:* no two changes have the same id. A device whose stored state went
back in time takes a new number before its first change.

- Rests on A6.
- Assumed by every proof of syncing. Whole-computer restores make it a daily
  matter: the design drops the device's key from the image, so that the
  restored machine signs in as a new device (`image_drops_device_key_file`).
  With a key kept in the TPM and restored on the same machine: nothing.

### n. Moving stored data loses none of it

Repair, repacking and moving off a box remove the old copy only when the new
one is complete. (Added: i speaks of what is unused; this is what is in use.)

*Exactly:* no step of repair, repacking, a change of ratio or a move lowers the
number of further losses a stripe survives, except a disk or box failing.

- Rests on A2, A3.
- Proved, model (`step_preserves_live`, `migration_safe`, `keeps_copy`).
  Proved, code, for the choice of steps (`ratio.apply_safe`,
  `repair.give_way_to_never_both`). Repacking's own check that a chunk has
  arrived (`stored_elsewhere`): tested
  (`a_bundle_written_anew_is_marked_once_the_new_one_is_stored`).

### o. What cannot be read is left alone

A file, list or note on the disk that this version cannot read, because it is
damaged or newer, is an error. It is never taken for "nothing there", and never
written over. (Added: it is how b, e and i fail in practice.)

*Exactly:* reading stored state gives its value, "absent" only when the system
says there is no such file, or an error; and no step that removes something
goes on after an error.

- Rests on A4.
- Tested: `a_log_that_cannot_be_read_stops_the_opening_and_stays_as_it_is`,
  `what_cannot_be_read_is_an_error_and_is_left_as_it_is`,
  `an_unreadable_session_folder_is_an_error_not_no_sessions` (on its branch).

## What was changed from the first list, and dropped

- *a* said "reported done" without saying by whom; now it does.
- *i* said "never" about uploads; an upload left for 14 days is the exception,
  and refusing it is part of the promise.
- *k* was two promises, one about safety and one about finishing. Only the
  first can hold without A8.
- *l* covered "everything"; a change that never left a burnt device is gone,
  and the app must have shown it as waiting.
- Dropped: a promise that a file which a program is still writing is kept at
  each write. No system promises it, and keeping every half-written state would
  fill history with broken files.
- Not here: who may read what (storage.md, What is proved, 9 to 21), and a
  person deleting for good on purpose, which asks for the name again.

## Found while writing this, in work not yet released

Each was shown by a small test on `device-backups-b7`, or is marked as read
only. The tests come with the fixes.

1. *(i)* Mended. The note of which chunks an upload holds is added to a file.
   After a crash in the middle of one entry, reading stopped at the torn entry
   for good: the resumed upload's later entries were written behind it and never
   seen, so cleanup freed the chunks and the backup could never be committed.
   The model says "pins on disk survive a crash", which is where it differed.
2. *(i)* Mended. "Recently deleted" counted its 30 days from the clock of the
   device that deleted. A backup deleted on a device whose clock was 40 days
   behind was freed at the next cleanup. The model has one clock. Now both that
   date and the days the cleaning device itself watched must be over, and every
   box and device heard just before.
3. *(j)* Mended. Restoring an empty file onto a name where a link stands emptied
   the file that the link points to, outside the target.
4. *(g)* Mended. A restore on Windows wrote `A.txt` and `a.txt` to one file, and
   counted two.
5. *(j)* Mended. A file was written under a name made from its own before it got
   its place, so a backed up file of that very name was lost; links never came
   back; nor did a Linux file with a backslash in its name, or a Windows name of
   more than 85 Japanese letters.
6. *(i)* Mended. Re-encrypting after a revoke asked its own question of what is
   used, without the backups, and left their chunks behind. There is one such
   question now, and everything that marks or frees asks it.
7. *(k)* Mended. A backup's commit, deletion or return that was told as failed
   could still be there, and one whose chunks were gone waited for ever.

Of images and whole computers, from the second reading; all mended, each with a
test that failed:

- *(j)* Blocks were left out with nothing said: striped, thin and RAID volumes,
  a volume with an older filesystem's mark, one not shut down cleanly.
- *(j)* A volume copied as its non-zero blocks kept a used disk's old bytes
  where it had zeros, and the read-back did not see it.
- *(j)* A disk could be erased that was only listed in a backup, or written to
  after it; a restore wrote over a disk without any permit.
- *(j)* Onto a smaller disk the new partition table was written before the
  filesystem had shrunk.
- *(j)* A box that was away marked a backup damaged for good; saving a check
  could undo what another device had written of the backup.

Of whole disks, found while joining the parts; all mended, each with a test:

- *(j)* What lay outside every partition was in no backup, with nothing said, and
  the disk could be erased all the same.
- *(j)* After a restore the disk was not made to write out before it was read
  back, so the system's memory could answer for it.
- An encrypted partition was opened by its UUID alone, for the backup, the check
  and the restore: with its clone attached, that other disk could be read, or
  written (`another_disks_container_is_not_written_through`).
- An encrypted partition in use was saved as if it held still
  (`an_encrypted_partition_in_use_is_not_saved`), and bytes behind a container
  shorter than its partition were in no backup
  (`bytes_behind_an_encrypted_container_are_kept_and_told`).
- After the check somebody could open the disk, write in an encrypted partition
  and close it again, and the erase went ahead
  (`a_disk_let_go_after_its_check_is_not_erased`).
- A restore cut off left a good partition table over half-written partitions
  (`a_restore_cut_off_leaves_no_disk_that_looks_whole`), and a larger disk kept the
  marks of an old disk array (`a_larger_disk_keeps_no_mark_of_what_it_was`).

Of backups of folders, all mended. Tests that failed: for all but the first; that a folder cannot be listed to its end no test provokes:

- *(j)* What could not be listed, and links that could not be read, were left
  out with nothing said, and no backup's record named what it lacks.
- *(j)* A file changed in the moment it was backed up, with the same size and
  times, was taken as unchanged by every later backup.
- *(j)* A link that took a file's name after the scan was followed, and a pipe
  held the backup up for ever.
- *(j)* A chunk that no box had whole any more was found and told, but the next
  backup did not send it again, though its bytes were on the disk: storage still
  listed it, and took it as there. Storage now stops counting on the bundle it
  sat in (`backup_lost`), once it has read it back itself with every box
  answering. What the device still has a copy of goes up again at once, the rest
  with the next backup that has the bytes. Nothing is deleted by it.

## The order of proving

First what loses files: b, c, d, f, i, j. Then a and e. For each, the decision
moves into a small function without clock, disk or network that Aeneas can
translate (`proofs/code/SUBSET.md`); the running code calls that function and
has no second copy of the decision. The function's theorem is what the model's
step assumes, so the model's result carries over.

| | The decision to move | Then proved |
| --- | --- | --- |
| i | which chunks are live; may this bundle go; is this deletion old enough; where does the note of an upload end | frees nothing live, for any clocks within A7 |
| j | is this backup complete; may this path be written | listed means whole; below the target |
| b, c, d | what a staged change becomes, given what was seen | no unseen version leaves the list; every file has a name; twice is once |
| f | which files may go | none pinned, open or unsent |

A theorem rests on Lean's three standard axioms only: no `sorry`, no added
axiom; A1 to A8 appear as hypotheses with these names. CI refuses a proof whose
Rust has changed (`proofs/code/check-source.py`). A proof that does not go
through is taken for a bug first: the smallest history becomes a failing test,
then the code is mended. A sentence on this page is changed only with a note
under "What was changed".
