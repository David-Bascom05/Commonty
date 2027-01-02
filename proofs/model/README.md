# Storage proofs

Lean 4 proofs of the twelve properties in `docs/design/storage.md` ("What is proved"). They model
the system (state machines and algorithms), not the Rust code; a later step connects the Rust
core to these models through Aeneas.

Build and check (Lean 4.36.0, Mathlib v4.36.0):

```
lake exe cache get
FBUILD_MEM=6G ~/.local/bin/fbuild lake build
FBUILD_MEM=6G ~/.local/bin/fbuild lake env lean Axioms.lean
```

`Axioms.lean` prints the axioms of every main theorem: only `propext`, `Classical.choice` and
`Quot.sound` appear. There is no `sorry` and no added axiom. Cryptographic assumptions are
hypotheses of the theorems that need them (structures `Hiding`, `SigSound`, the predicate
`NoCollisionFound`), never global axioms. Findings that contradict or sharpen the design are at
the end.

## The add key (`Storage/Adder.lean`)

For `core/storage/store/src/adder.rs`. Whatever a locked phone asks of a box, `Storage.Adder.add_keeps_others` and `add_keeps_parts`: every name outside its own
drop, and every part that was there, stays as it was; `removed_adds_nothing` and
`old_generation_adds_nothing`: a removed device's key adds nothing; `replaced_never_stands`: a
grant once replaced never counts again, in whatever order grants are shown; `drops_within_half`:
all drops together stay within the half they share.

## 1. Durability (`Storage/Durability.lean`, `Storage/ReedSolomon.lean`, `Storage/PlacementDistinct.lean`)

`Storage.durability_distinct`: a `k + m` stripe whose sibling list names distinct places, after
losing any set of at most `m` places, keeps at least `k` pieces. `Storage.rebuild_after_failures`:
and decoding those survivors gives the data back. `Storage.lost_le_of_perDomain`: with at most
`a` pieces per region (or home, box, disk), losing `f` of them loses at most `f * a` pieces;
`Storage.survivesLevelLosses_of_spread`: so the stripe survives `f` losses at that level
(`SurvivesLevelLosses`) whenever `f * a ≤ m`; `Storage.spread_region_to_home` and its siblings
carry a spread down the levels. The rebuild rests on `Storage.RS.decode_encode`, Reed-Solomon's
"any `k` of `n` pieces at distinct evaluation points rebuild the stripe", proved over any field
by Lagrange interpolation (no assumption). The placement rule David decided (never two pieces
of a stripe on one disk) is the algorithm `Storage.PlacementDistinct.placeDistinct`; see "Spec
rules and their theorems" below. Assumptions: evaluation points distinct (`n ≤` field size, e.g.
256 for GF(256)); pieces modelled as one field symbol (a real piece is many symbols, each
position independently). The earlier regions-first rule, which could share a disk, is kept in
`Storage/PlacementRule.lean` as the record of finding 1.
Large files then keep a data piece in the owner's home (Rust `place::local_first`):
`Storage.LocalPiece.Pick` is what it may do (keep, reorder, or put one unused place in a slot
when the stripe survives at least what it did, the Rust `no_worse` check);
`pick_placeDistinct_survives_all_levels` and `pick_keeps_every_guarantee`: a pick of the rule's
placement survives every loss the placement did, with one piece per disk, so the preference
never reduces the spread `placeDistinct` guarantees.

## 2. Repair never makes things worse (`Storage/Repair.lean`, `Storage/RepairCleanup.lean`)

`Storage.Repair.step_preserves_live`, `step_liveCount_mono`, `step_spare_mono`: in the repair
state machine (boxes failing and returning, Worker leases granted and expiring, rebuilt copies
written and never committed, commits, cleanup of stray copies) no step other than a box failing
makes a live piece not live, so none lowers the live count or the spare count, interrupted
repairs included. `commit_liveCount`: a commit raises it by exactly one; `fail_liveCount`: a
failure lowers it by at most one; `step_preserves_injective`: the sibling list keeps naming
distinct boxes. `Storage.RepairCleanup.step_preserves_live`: the same with the copies boxes
physically hold, when removing a stale copy first checks the current sibling list does not
point at it. No assumptions. Without that check it is false: finding 3.

`Storage.WorkerAdversary.keeps_copy`, `step_keeps_copy`, `step_inv`, `step_spare_mono`: the same
with a Worker that lies. It may sign any receipt and grant any lease at any time; the owner's
devices may sign any keep records, at once and from stale views; any record may be given to
any box again and again (old ones put back); boxes check and delete as separate steps, in any
interleaving; boxes fail and return. A piece with a copy keeps one unless a box holding it
fails or loses it, and no step but a failure lowers the spare count. The rule that makes it
true: a box drops its copy only for a place above its own (finding 10).

## 3. Repair finishes, by one box (`Storage/Repair.lean`)

`Storage.Repair.at_most_one_committer`: at any moment at most one box may commit the rebuild of
a piece (the Worker's lease holder); `commit_by_lease_holder`: every commit is by it;
`no_duplicate_rebuild`: between two commits of the same piece it went missing again.
`exactly_one_repairer`: when all boxes see the same state, the fixed rule (holder of the next
live sibling) names exactly one box. `divergent_views_two_repairers`: with different views two
boxes both decide to rebuild, which is why the lease, not the rule, guarantees one rebuild
(finding 2). `repair_finishes`: in any run, under `Fair` (from some time on no box fails, at
least `n` boxes are up, the stripe still has `k ≥ 1` live pieces, and whenever repair is
possible a commit eventually happens) the stripe returns to all `n` pieces live and stays
there. Assumption: `Fair`, a fairness hypothesis on the run (the Worker keeps granting leases
and lease holders finish or lose their lease). Boxes may keep returning and stray copies may
keep appearing during that time.

## 4. Changing the ratio is safe (`Storage/Migration.lean`)

`Storage.Migration.migration_safe`: in every state reachable by writing new pieces (on distinct
places) and removing old ones only once the new set is complete, stopped after any step,
losing any `min old.m new.m` places leaves the file rebuildable from the old pieces or the new.
`migration_safe_phase` gives the sharper `old.m` while the old set is complete and `new.m` once
the new one is. `early_drop_unsafe`: dropping an old piece before the new set is complete can
leave a file one failure destroys. No assumptions beyond property 1's.

## 5. Cleanup never removes what is still used (`Storage/GC.lean`)

`Storage.GC.sweep_safe`: in every state reachable by any interleaving of uploads (pin a chunk,
find it stored or write it, commit a version, abort), versions being forgotten, and
mark-and-sweep cleanup, a chunk cleanup may sweep is neither referenced by a kept version nor
pinned by an upload in flight. `kept_refs_stored`: every chunk of every kept version is stored,
at every point. The mechanism: uploads pin a chunk before the dedup check, and a pin made while
cleanup runs also marks the chunk (a write barrier). `naive_gc_loses_chunk`: without the
barrier, a concrete interleaving commits a version whose chunk was swept (finding 4). No
assumptions.

Device backups (`Storage/BackupGC.lean`, docs/design/device-backups.md): the same system plus
committed backups with their chunk lists, deleting one (it waits in "Recently deleted"),
bringing it back within 30 days, expiring it after, and upload sessions whose pins are on the
device's disk, so a crash keeps them and loses only what the upload held in memory.
`BackupGC.sweep_safe`: a chunk swept is named by no kept version, no backup listed or recently
deleted, and no upload in flight, crashed ones included. `backups_stored`: every chunk of every
such backup is stored at every point. `recently_deleted_restorable`: a backup deleted under 30
days ago has every chunk and can be brought back. `crashed_upload_resumes`: every chunk an
upload saw stored stays stored and pinned until it commits or is given up, so a resumed upload
finds it again. No assumptions.

## 6. Thinning history (`Storage/Thinning.lean`)

`Storage.Thinning.thin_sublist`: the result is a sublist (so a subset) of the input.
`thin_keeps_newest`: the newest version is kept. `thin_keeps_window` and, for the default policy,
`default_keeps_30_days`: every version inside the full-keep window is kept. Also `thin_idem`
(thinning twice at the same time is thinning once) and `thin_keeps_bucket` (every day or month
that had a version keeps one, its newest). Assumption: "newest" is by the version timestamps
recorded. The default chooses by size and change rate (Rust `history::default_policy`: 8 MB or
more, saved at least once a week over the last 13 weeks); `Storage.Thinning.byRate` is that
choice over any policy, and `byRate_sublist`, `byRate_keeps_newest`, `byRate_keeps_window`,
`byRate_idem` keep the guarantees whichever it chooses (idempotent even though thinning can take
a file below the rate); `byRate_rare_kept`: a file under the rate is kept whole.

## 7. Syncing converges (`Storage/Index.lean`)

`Storage.Index.merge_comm`, `merge_assoc`, `merge_idem`, `merge_eq_sup`: the per-owner index (the
set of all versions, with parents) under merge is a join-semilattice, a state-based CRDT.
`converge`: devices that start from the same index and receive the same batches, in any order,
with repeats, have equal indexes; `converge_versions`: it depends only on the set of versions
received, however batched; `converge_view`: so they show the same main versions and conflicts.
With deletes for good, `converge2` and `merge2_*` for the pair (versions, purged ids). No
assumptions.

## 8. Keeping both never loses a version (`Storage/Index.lean`)

`Storage.Index.keep_both`: every version any device saved, once a device has received it, is
shown under its path as the main version, a conflict, or history, whatever else is received.
`concurrent_saves_both_shown`: two devices saving the same path without seeing each other's save
end, after sync, with both versions as heads, each main or conflict, at most one main.
`main_exists`, `main_unique`: every path with a version has exactly one main version, given
`ParentsOK` (parents are versions of the same path with a smaller Lamport clock) and
`IdsUnique`; both are pairwise, so they hold for every device if they hold for the set of all
versions ever saved, and `save_parentsOK` shows saving keeps them. `save_is_main`: a version
just saved is its path's only head. `keep_both_unless_purged`: with deletes for good, every
version not deliberately purged is still shown. Assumptions: version ids are never reused
(`IdsUnique`, `Fresh`).

## 9. What boxes and the Worker learn (`Storage/BoxView.lean`)

`Storage.BoxView.box_view_independent`: two owner states whose stored bundles have the same
sizes, ratios and sibling lists give every box an identical view (bundle names, piece indices,
piece bytes as observed, sibling lists), whatever their keys and plaintexts.
`worker_view_independent`: the same for the Worker (names and sibling lists). Assumption: the
hypothesis structure `Hiding`, a symbolic (Dolev-Yao style) idealisation of the encryption
library and of keyed naming: what can be observed of a piece's bytes depends on the plaintext
only through its length, and what can be observed of a keyed name only on the bundle's
position, not on the key or content. It is a statement about a snapshot of stored state: see
finding 6 for what a box learns over time. Sizes include compression: each chunk is compressed,
then padded to its Padmé length before sealing, so a box learns the top O(log log L) bits of a
chunk's compressed length, which bounds a CRIME-style probe (chosen data mixed with secret data
in one chunk) to those bits.

## 10. A changed piece is found before it is used (`Storage/Integrity.lean`)

`Storage.Integrity.tampered_rejected`: a received piece that differs from the real one is not
accepted. `read_correct`: whatever the boxes send, a read that returns data returns the
stripe's data. `read_sound`: the same for the full read (check the sibling list's signature,
then each piece's fingerprint, then decode). `read_available`: if `k` real pieces arrive, the
read succeeds. Assumptions: `SigSound` (the signature scheme is unforgeable and the owner signs
only sibling lists with the real fingerprints) and `NoCollisionFound` (no delivered piece
collides with the real piece's hash: collision resistance, stated for the pieces of this read).

## 11. The recovery key recovers everything (`Storage/Recovery.lean`)

`Storage.Recovery.decode_encode`: decoding the recovery key (the master key as nibbles plus a
checksum) gives the master key. `encode_decode`: a recovery key that decodes is the encoding of
its key (the codec is a bijection onto valid recovery keys). `recover_all`: from the recovery
key alone every derived key (file keys, the chunk-naming key, the index key, device-approval
keys) is recovered, equal to the owner's. Assumption: every key the owner uses is derived from
the master key by the KDF (finding 7); recovery also needs the pieces still on boxes (property
1). "Without any key, nothing can be" is property 9.

Since devices hold no master key (storage.md, Keys), the keys files and the index are sealed
under come in owner key generations; `Storage.Generations.recovery_reaches_all`: the recovery
key alone reaches every generation, given the newest is sealed to its X25519 half (every
generation the client makes is, `Generations.honest_seals`) and each earlier generation is
sealed under a later one (not always the next: the root, taking an account back, moves past
every generation a branch made). Generation 0 is the master-derived keys of `recover_all`. Assumption: ideal sealing
(a seal opens only with its recipient's secret), in the shape of `Knows`.

## Revoke (`Storage/Generations.lean`; accounts.md, What is proved 5)

`Storage.Generations.revoke_safe`: after a revoke's re-encryption, when every current bundle is
sealed under a generation above the revoke's, nothing the revoked devices hold opens one, even
together with everything every box stores. The adversary holds every revoked device's secret
and every generation up to the revoke's (`Revoked`); `revoked_learns_nothing_new`: from that
and the boxes' contents it learns nothing else, given no later generation is sealed to anything
it holds (`SealedAfter`, which the client's own seals satisfy: `honest_seals`).
`device_reaches_older`: a device knowing a generation reaches every older one. Symbolic model
(Dolev-Yao): ideal sealing and AEAD.

## Accounts on boxes (`Storage/AccountChain.lean`)

`Storage.AccountChain.revoked_stays_out`: a box held an account in which device `d` was revoked;
whatever is later offered, deleted or replayed, in any order, if the box lists `d` again then a
link after the revoke signed by someone other than `d` brought it back, or the owner took the
account back with the root key (`fork_by_root`: a branch is taken only at a link the root
signed; `run_prefix`: otherwise what a box held stays a prefix of what it holds). `run_valid`:
a box only ever holds a valid chain; `readmit_needs_other`: in a valid chain a device comes back
only by another's signature. The rule is the code's `core::account::may_replace`
(`proofs/code/`, `account.may_replace_spec`, `may_replace_never_back`). No assumptions beyond
signatures being checked (a link's signer is who signed it).

`device_holds_own_owner`, `device_never_holds_another_owners`: a device knows its owner's root
from how it was set up and takes an offered chain only when it is valid for that root (and,
once it holds one, by the boxes' rule; the code's `account::newer`), so whatever boxes serve,
another owner's valid chain included, it only ever holds chains rooted at its own owner.

## Replacing the recovery key (`Storage/HandOver.lean`, `Storage/HandOverKeys.lean`; storage.md, What is proved 13)

`Storage.HandOver`: the account chain with hand-overs (`handTo`, `witness`): every link after the
first is signed by the root in force or a device of the link before; a hand-over is signed by the
root in force, witnessed by a device of the link before (the Rust asks a vouched one, a subset),
to a key never a root nor a device of the link before; no root is ever a device. A box takes an
offered chain that extends its own, or a longer branch signed at the fork by the root in force
that leaves after its last hand-over (`pinned`), or wins the race (`RaceWins`): at the one fork
where the chains part, the offered branch hands over, a device vouched for at the fork (`Vouched`:
the first link's, and those a vouched device added; the root alone only removes) took part in it
(`Backed`: signed a link or witnessed a hand-over while still listed), and none took part in the
held branch. `past_pin_only_race`: a chain that leaves the held one at or before a hand-over it
holds is taken only by that race; `race_at_fork`: only where the two chains part;
`race_backed`: only when such a device took part; `unbacked_never_wins`: removing every vouched
device with the root wins nothing; `backed_never_rolled_back`: a held branch such a device took
part in is never displaced; `owner_wins_race`: the owner's backed branch takes a box a rival
reached first. `run_keeps_hand_over`, `second_hand_over_refused`, `one_successor` and
`old_root_refused` hold for every run of offers no device of the account (up to the hand-over,
`DevicesUpTo`) took part in, so for everything a holder of the old key alone (with devices of its
own making) can make: a box keeps the hand-over it took, a recovery-path one included, the old
root signs no later link and the box takes no record or request it signs. `run_valid`: what a
box holds stays valid. The code's rules: `account.chain_ok_spec`, `race_wins_spec`,
`past_pin_only_race`, `old_root_refused` (`proofs/code/`).

`Accounts.Vouched` (accounts.md, Losing things): the users Worker's side. `attacker_keeps_vouched`:
the holder of the old recovery key and of ways it added (none vouched), within a week of log
time, removes no vouched way and cannot hand the root over, whatever it signs or replays;
`vouched_step_clears`: any step of a vouched way cancels every ask; `rotate_clears`: a hand-over
leaves nothing the old root asked and lists only vouched ways; `lost_all_recovers`: with every
device lost, the recovery key alone adds a device, asks, removes the lost ways a week later and
hands the root over, and the new device is vouched.

`Accounts.Removals` (accounts.md, Losing things): removing a vouched way, and "Is this you?".
`gone_only_by_completion`: a way leaves only by a completed ask; `one_device_silences_none`: a
way's ask removes nobody and silences nobody; `device_completion_waits` and
`vouched_ask_waits_a_day`: any completion but the root's is by the way that asked, after its
full wait (a day from a vouched way), never of a disputed ask; `target_cannot_escape`: a way
asked of adds, asks and completes nothing; `held_decided_by_root`: a held ask is completed by
the root alone; `hold_keeps_target_silent`: while held, the way it would remove takes no step;
`hold_only_delays` and `hold_never_unsuspends`: a hold changes no way, ask or root, and every
other step taken with holds is taken without them.

`anchored_keeps`: a box that takes a chain only at the users log's root (`astep`, `arun`) keeps
what it holds, an empty box included, against every offer at a root the log does not hold:
whatever a holder of the old key and keys of its own offers; `anchored_takes_owner`,
`anchored_within`: the anchor only narrows what a box takes.

`Storage.HandOverKeys`: symbolic, as `Storage.Generations`, with numbered roots.
`sealed_only_to_new_root`: when every link seals only to its recovery half and devices and the
recovery half changes only at a hand-over (the code's `chain_ok`, `account.sealed_after_hand_over`),
every link from a hand-over to the new root on seals only to the new root and the devices.
`old_root_learns_nothing_new` and `hand_over_safe`: a holder of the old key, of every generation
before the hand-over and of everything boxes store learns no later generation, so opens no
bundle rewritten after it. `new_root_reaches_all`: the new key alone reaches every generation.
What the old key still opens (whatever it copied before) is in storage.md.

## Where boxes are (`Storage/Located.lean`)

The placement proofs take each place's region and home as given. `Storage.Located`: a device
takes them only from statements it checks (`core/storage/store/src/locate.rs`). With the signature
scheme unforgeable (`Sound`, a hypothesis), `region_signed_by_worker`: a region a device uses
for a box is one the Worker signed for that very box; `home_signed`: a home is the owner's own
name for it, signed by one of the owner's signers, or the home the Worker signed for it;
`box_cannot_place_itself`: so a box nothing signed mentions is in no region or home a device
takes (the code's "unknown"), whatever it or anyone sends. That the Worker signs the truth
(Cloudflare's view of the address) is not proved: it is the service's word, and a wrong label
only changes how far pieces spread, never what is kept.

## Owners isolated (`Storage/Owners.lean`)

`Storage.Owners.isolated`: on a box keeping many owners' records, any run of writes and account
changes signed by keys that are not owner A's signers leaves A's records and signers exactly as
they were; `other_owner_changes_nothing`: so nothing owner B's root or devices sign changes A's
records. A box takes a write in an owner's space only from that owner's signers, and only they
change who its signers are. No assumptions beyond signatures.

## A removed member (`Storage/Removal.lean`; storage.md, What is proved 14)

A box takes as removed the owners a read of the users log names (the log checked whole on the
box, so a name there is an admin's signed removal), noting the time it first saw each.
`Storage.Removal.removed_kept`: a removal, once seen, stays, with that time, whatever comes
after (a log that later leaves it out included). `removed_refuses`: no write changes a removed
owner's space. `erase_needs_grace`: an erasure changes only the space of an owner removed at
`s`, and only at `t ≥ s + grace` on the box's clock. `member_untouched`: an owner no read
names, with no write signed by its signers, is never removed and keeps its space exactly as it
was through any run of reads, erasures of other owners and writes. So "only the owner decides
that a copy goes" has one exception, an admin's removal, and it reaches the removed owner alone.
Assumption: the log check (signatures, and an admin signed the removal), as in the accounts
proofs.

## Whom a box serves (`Storage/Membership.lean`; storage.md, What is proved 15)

A box serves the storage names the last read of the users log holds with a root in force (the
log checked whole on the box; a removed account's root is no key), and the owners its own sealed
settings list, never one a read named removed. `Storage.Membership.serves_iff`: after any run of
reads and writes, the box serves `o` exactly when the last read held `o` or its list names `o`,
and no read ever named `o` removed; `unread_serves_list`: a box that has read nothing serves its
list alone. `write_needs_member`: a write changes an owner's space only when the box serves that
owner and one of its signers signed it; `member_write_taken`: and every such write is taken.
`removed_never_served`: a removal once seen stays, whatever later reads hold. Assumption: the log
check, as in the accounts proofs. Not modelled: the roots kept on disk across a restart, which
stand alone only for members they named and for ten minutes.

## Receipts name the owner (`Storage/Receipts.lean`)

`Storage.Receipts.receipt_counts_only_for_its_owner`: when the arbiter signed receipts only for
owner A's leases, no receipt counts for a piece of another owner B, whatever bundle, ratio and
piece they share; `counts_needs_a_lease_of_that_owner`: anything that counts for B was signed
for a lease of B's. `unbound_receipts_confuse_owners`: without the owner in the signed message
(receipt v1) the two are the same message, which is why v1 receipts are no longer taken.
Assumption: signatures unforgeable (a receipt counts only if the arbiter signed its message).

## 12. Spot checks (`Storage/SpotCheck.lean`)

`Storage.SpotCheck.pass_count`: of the `T ^ N` equally likely sequences of `N` independent
uniform checks over `T` pieces, exactly `held ^ N` pass. `pass_probability`: so a box that lost
a fraction `p` passes all `N` with probability exactly `(1 - p) ^ N`.
`pass_probability_le_exp`: at most `exp (-p * N)` (under 0.7 % for `p = 0.1`, `N = 50`). Proved
by finite counting, no probability axioms. Assumption: a box passes a check only if it holds
what was asked for, which requires a check that needs the piece's bytes (finding 5;
`digest_only_box_passes`).

## Reading on the device (`Storage/LocalRead.lean`, `Storage/OneBox.lean`; storage.md, Reading on the device)

`Storage.LocalRead`: the client, its sync, the uploader, saves and the window's reads as
concurrent actors over device states in a lattice (the catalog, grow-only under
`Index.merge`). The client goes out for a sync step leaving a read copy (`leave`), the sync
takes in (`syncWork`), saves while it is out go to the inbox (`inboxWrite`), it comes back and
takes the inbox in (`back`), changes at home move the copy too (`change`). A read returns the
copy joined with the inbox. `inv_step`: the copy is never newer than the client and the last
confirmed state is never newer than a read; `read_not_older`: no read rolls back what the device
confirmed; `read_mono_reach`: reads only move forward along any run; `refresh_converges`: after
one whole sync with the boxes' signed state, every read from then on holds it. `read_finishes`:
a reader finishes, with the answer or the deadline's error, within `T + 1` of its own steps
against any run of the device (its step does not read the device's state); `read_progress`,
`never_stuck`: each reader step brings the end nearer. `old_read_starves`: the design before,
where a read waited while the sync had the client, never finishes against a sync that keeps
it. Assumption: taking the copy is one atomic step (the code's `Views::take`: one short lock,
never held across a wait); the network deadline `T ≥ 1`.

`Storage.OneBox`: each piece is asked of its holders one at a time, nearest first, taking the
first answer that matches the signed fingerprint. `read_verified`: whatever the boxes send, a
one-box read returns only the stripe's data (by `Integrity.read_correct`);
`read_available`: it reads the stripe whenever `k` pieces each have one honest holder anywhere
in their list; `asks_only_until_good`, `nearest_good_is_alone`: no box after the first good
answer is asked. Assumption: collision resistance for every piece sent (`NoCollision`).

Code side (core/storage/store/tests/reads.rs, app/tauri/src/device.rs tests):
`read_copy_is_the_client_as_it_was_and_writes_nothing` (`leave`, `view_monotone`),
`reads_stay_instant_during_a_sync` and `_during_an_upload` (`read_finishes`, under 50 ms),
`reads_and_saves_during_a_sync` (`inboxWrite`, `back`), `no_rollback_across_syncs`
(`read_mono_reach`), `kept_chunk_tampered_is_refused` (`Integrity.read_correct` on kept
bytes), `one_box_read_asks_one_box` (`nearest_good_is_alone`), `one_box_falls_back_to_the_next`
(`read_available`), `one_box_bad_piece_falls_back` (`read_verified`).

## Spec rules and their theorems

Every rule that came from a finding, with the theorem proving the corrected mechanism safe.

1. **Never two pieces of a stripe on one disk; target vs effective ratio; growth**
   (`Storage/PlacementDistinct.lean`, `Storage/EffectiveRatio.lean`). With `D ≥ 1` distinct
   disks, `min n D` pieces are stored at the effective ratio `Storage.effective r D`, which is
   the Rust `ratio.rs::effective_ratio` line for line (`Storage.effectiveRatio`, tied by
   `effectiveRatio_eq` for valid ratios): the target when `D ≥ n`; `k + (D - k)` when
   `k ≤ D < n`; `max 1 ⌈D·k/n⌉` data and the rest parity when `D < k` (4+4 on 2 disks is 1+1,
   `effective_4_4_on_2`; one disk is 1+0, `effective_one_disk`; `effective_of_enough`).
   - at most one piece per disk, always: `placeDistinct_nodup`; the old `a1, b1, b2, a1` is
     impossible: `old_counterexample_impossible`;
   - the number stored is `min n D` and equals `k' + m'`: `placeDistinct_length`,
     `Storage.effective_n`, `placeDistinct_length_eff`;
   - rebuildable whenever `k'` pieces survive, and any `m'` disk losses leave `k'`:
     `placeDistinct_rebuild`, `placeDistinct_durable`;
   - the regions bound for the stored pieces: `placeDistinct_perRegion_le` (if every region has
     at least `c` disks and `min n D ≤ R * c`, no region holds more than `c`),
     `placeDistinct_survives_regions`, and with at least `n` regions
     `placeDistinct_one_per_region` and `placeDistinct_survives_all_levels` (any `m` losses at
     any level, at the target ratio). Without the per-region disk count the bound can fail: a
     region with one disk fills, and the others take more;
   - growth, by the migration steps of property 4 stopped at any step (reusing
     `Migration.migration_safe`): `growth_safe_min` (always survives `min m'₁ m'₂` losses),
     `growth_safe` (every loss survived before, when the spare count does not drop),
     `growth_safe_below_k` and `growth_safe_from_k` with `effective_spare_mono_below_k` and
     `effective_spare_mono_from_k` (the spare count never drops below `k` disks, nor from `k`
     on). It can drop crossing `D = k`: finding 9.

2. **Repair commits gated on a lease per (stripe, piece) from an arbiter.** Boxes' views do not
   enter the grant or commit steps, so any divergence is allowed: `Repair.at_most_one_committer`,
   `Repair.commit_by_lease_holder`, `Repair.grant_between_commits` (between two committed
   rebuilds of a piece, the arbiter granted a new lease: one commit per lease),
   `Repair.no_duplicate_rebuild`; repair still finishes under fairness: `Repair.repair_finishes`.
3. **Re-check the current owner-signed sibling list before removing a stale local piece.**
   `RepairCleanup.step_preserves_live` and `RepairCleanup.checked_step_liveCount_mono`: no step
   but a box failing lowers the live count, the rebuilt-back case included (the model allows
   rebuilding onto a box that holds a stale record; `unchecked_run_reachable` is a run of it).
4. **Cleanup with a write barrier; uploads pin before the dedup check.** `GC.sweep_safe`,
   `GC.sweep_step_safe`, `GC.kept_refs_stored`, `GC.pinned_seen_stored`, under any interleaving.
5. **Spot checks over a per-piece Merkle root, answered with a leaf and its path**
   (`Storage/SpotCheckMerkle.lean`, hash assumption `Binding`). `pass_real_leaf`: passing needs
   the real leaf. A fingerprint-only box: `fingerprint_box_pass_count` (it gets the leaf right
   for at most `|Digest| * |Leaf|^(L-1)` of the `|Leaf|^L` pieces, so with probability at most
   `|Digest| / |Leaf|` for ciphertext pieces) and `fingerprint_box_pass_le` (passes at most
   that often). A box missing a fraction `p` of a piece's leaves: `passes_iff_held` and
   `merkle_pass_probability` (exactly `(1 - p)^N`), with `SpotCheck.pass_probability_le_exp`.
6. **All keys derived from the master key, or stored encrypted under a master-derived key.**
   `Recovery.recover_all` (derived keys, including `deviceApproval d` for any device, however
   late), `Recovery.recover_wrapped_key` and `Recovery.recover_device_keys` (random keys of
   devices approved later, stored wrapped; assumption: the `AEAD` decrypts what it encrypted).
7. **Permanent deletion as a grow-only tombstone set.** `Index.converge2`, `Index.merge2_comm`,
   `merge2_assoc`, `merge2_idem` (still a semilattice, devices converge),
   `Index.tombstone_never_reappears` (a tombstoned version is never visible again, after any
   merges in any order), `Index.purged_mono`, and `Index.keep_both_unless_purged`.
8. **Only the owner's signed keep record lets a box drop a copy, and only for a higher place.**
   `WorkerAdversary.keeps_copy`, `step_keeps_copy`, `step_inv`, `step_spare_mono`, with the
   code's check proved in `proofs/code/` (`repair.give_way_to_spec`, `give_way_to_never_both`).
   The Worker's receipts delete nothing. Without the order: `unordered_keeps_lose_piece`.

## Model to implementation

The names are meant to match the Rust core: `Place` (region, home, box, disk), `Placement`
(sibling list, `pl[i]` is piece `i`), `Ratio` (k, m), `PlacementRule.choose`/`placeAll`,
`Repair.State` (`loc` = sibling list, `up` = liveness view, `claim` = Worker lease, `stray`),
`Repair.repairer` (the fixed rule), `GC.State` (`stored`, `kept`, `pins`, `seen`, `marked`),
`Index.Version` (id = device + seq, path, time, Lamport clock, parents, deleted, chunks),
`Index.merge`/`save`/`heads`, `Thinning.thin`, `Integrity.readStripe`/`read`,
`Recovery.encode`/`decode`, `RS.encode`/`decode`. Sets are Mathlib `Finset`s where the order
does not matter; the Aeneas step will need refinement lemmas from the Rust collections to them.

## Findings

What the proofs turned up against the design. Each has a Lean counterexample or a proof of the
corrected statement.

1. **Resolved by "never two pieces on one disk" (spec rule 1).** Regions first could put two pieces on one disk while other disks were free. Two regions, one
   disk `a1` in the first, three disks of one box in the second, a 2+2 stripe: the rule places
   `a1, b1, b2, a1` (`regions_first_shares_disk`), and losing disks `a1` and `b1` (`m = 2`
   places) leaves one piece of two needed (`regions_first_disk_loss`). So "losing any m places
   leaves every file rebuildable" is false for disks, and pieces share disks whenever regions are
   fewer than pieces, not only when places are. The rule is making a real trade: that placement
   survives losing either region, the one-per-disk placement does not
   (`regions_first_region_loss`). Proved instead: `placeAll_survives_all_levels` (at least `n`
   regions: any `m` losses at any level), `placeAll_survives_regions` (`f * ⌈n/R⌉ ≤ m`), and
   `survives_of_perDomain` at any level. David decided: never two pieces on one disk, fewer
   pieces at an effective ratio when disks are short, re-encode up as disks are added.
2. **Resolved (spec rule 2).** The fixed repair rule alone does not make a rebuild happen once. Two boxes with different
   views both decide to rebuild (`divergent_views_two_repairers`). One rebuild comes from the
   Worker's lease (`at_most_one_committer`, `commit_by_lease_holder`); the rule is the right
   default claimant (`exactly_one_repairer` when views agree). The commit must be gated on the
   lease.
3. **Resolved (spec rule 3).** Removing a returning box's stale copies must check the current sibling list. A piece
   rebuilt away from box 1 and later rebuilt back onto box 1: removing the remembered stale copy
   deletes the live one, lowering the live count with no failure
   (`unchecked_cleanup_loses_piece`, `unchecked_run_reachable`). With the check, property 2
   holds (`RepairCleanup.step_preserves_live`).
4. **Resolved (spec rule 4).** Cleanup needs a write barrier, and uploads must pin before the dedup check. Without the
   barrier, an upload reuses a leftover chunk that cleanup then sweeps, and commits a version
   referencing it (`naive_gc_loses_chunk`). With it, `sweep_safe`.
5. **Resolved (spec rule 5).** A spot check must need the piece's bytes. Answered with a fingerprint compared to the
   signed sibling list, a check is passed by a box that kept only fingerprints
   (`digest_only_box_passes`). Workable: a Merkle root per piece in the sibling list, random
   leaf challenges answered with leaf and path; then `p` is the fraction of leaves lost and the
   `(1 - p)^N` bound holds given collision resistance.
6. **Boxes learn more than sizes, counts and locations over time.** Property 9 is proved for a
   snapshot of stored state. Over time a box sees when pieces arrive, are read and are removed:
   which pieces are read together, how often, when data is deleted, and that a save uploaded
   nothing (dedup). The design text should say "stored state", or reads and writes need padding
   and batching.
7. **Resolved (spec rule 6).** Recovery holds only if every key comes from the master key. If device approval creates an
   independent key that wraps file keys and that wrapping is not also kept under a
   master-derived key, the recovery key alone does not recover those files.
8. **Resolved (spec rule 7).** Deleting for good cannot be a removal from the index. The next merge with a device that
   still has the version brings it back (`local_removal_resurrected`). It is a second grow-only
   set of purged ids; proved convergent (`converge2`), nothing else lost
   (`keep_both_unless_purged`).
9. **Open: with the code's `effective_ratio`, adding the `k`-th disk can lower the spare
   count.** 4+4 on 3 disks is 2+1 (survives a disk loss); on 4 disks it is 4+0 (survives none)
   (`effective_spare_drops_at_k`). So "adding disks never lowers spare" is false at `D = k`;
   it holds below `k` and from `k` on, and growth always keeps `min m'₁ m'₂`
   (`growth_safe_min`). Suggested fix, proved: drop the `disks >= k` branch and use
   `max 1 ⌈D·k/n⌉` data pieces for every `D < n` (`Storage.effectiveProp`). Its spare count
   never drops as disks are added (`effectiveProp_spare_mono`), it is never below the code's
   (`effectiveProp_spare_ge`), its overhead stays within the target's `n/k`, and growth is safe
   across `D = k` (`growthProp_safe`).
   **Closed (2026-12-03), differently:** David chose safety over overhead. The code uses
   `Storage.effectiveSafe`: `min m (D-1)` spare pieces below `n` disks, the rest data, so
   2+1 on two disks is a 1+1 mirror where the proportional rule gave 2+0. Proved: the stripe
   is `min n D` pieces (`effectiveSafe_n`) with at least one and at most `k` data pieces
   (`effectiveSafe_data_pos`, `effectiveSafe_data_le`), spare never drops as disks are added
   (`effectiveSafe_spare_mono`), no one-piece-per-disk rule has more spare
   (`effectiveSafe_spare_max`), so never less than the proportional rule
   (`effectiveSafe_spare_ge_prop`), and growth is safe at every step (`growthSafe_safe`).
   The cost: below the target the overhead can exceed `n/k` (a mirror is 2x for 2+1's 1.5x).

10. **Resolved (spec rule 8).** A lying Worker could get every copy of a piece deleted. A box
   dropped its copy when the newest Worker-signed receipt named another place whose copy it
   had checked. The check and the delete are separate steps. Box A checks box C's copy against
   a receipt naming C; the Worker signs a newer receipt naming A; C checks A's copy against it
   and deletes; A deletes. No box fails (`receipt_rule_loses_piece`; the Rust test
   `a_lying_worker_gets_no_piece_deleted_from_every_box` loses two pieces of a 2+1 stripe this
   way). Moving the decision to records the owner signs is not enough on its own: two devices
   signing at once can keep the piece on A in one record and on C in the other
   (`unordered_keeps_lose_piece`). The fix: a copy only gives way to a higher place. Then the
   highest copy never goes but by a failure, whatever is signed or replayed (`keeps_copy`).
   The cost: which of two copies stays is decided by place number, not age, and a copy above
   the one the owner keeps waits for the next record.

11. **Resolved (security review, 2026-12-03).** A box that missed a revoke could take a link
   the revoked device signed off the old head, and then refuse the revoke. Boxes take a chain
   only when it extends the one they hold, or is a longer branch the root signed
   (`AccountChain.revoked_stays_out`, `fork_by_root`); the account is never deleted, and a box
   keeps its newest head apart so an older chain is refused even if the chain is lost.

Smaller notes:
- The main version of a conflicted path is chosen by device clock; a device with a clock far
  ahead keeps winning. Nothing is lost.
- With three concurrent saves, two can both be conflicts beside a third; the proof states each
  is main or conflict and at most one is main.
- Thinning is proved per run. Runs at different times differ from one run at the later time in
  which version represents a month, not in whether one does.
- Repair is proved to finish with any free up box as target; that targets keep the placement
  rule's region spread is not proved (place rebuilt pieces with `PlacementRule.choose`).

## Accounts (`Accounts/`, docs/design/accounts.md "What is proved")

Same project, library `Accounts`; `Axioms.lean` lists its theorems too (all on `propext`,
`Classical.choice`, `Quot.sound` only). Items 1, 2, 3, 4, 6, 7, 8 and 9 to 12 are modelled here, and the
sign-in parts of 3 and 5 (holds, ways in, revokes, password guesses, below). The model follows `core/accounts/core` rule for rule, except that it has
no CancelInvite, Demote or Remove (admins taking back an invite, making an admin a member again,
removing an account) and no removed accounts in sign-in: those are proved only of the Rust, in
`proofs/code/accounts-lean` (`log.apply_own_key`, `log.apply_owner_kept`,
`log.apply_removed_refused`, `signin.check_removed`, ...). The Aeneas proofs there are about the
Rust itself.

Adversary, in every theorem below: any party submits any message, replays any old one, and
the Worker reorders, drops, delays and time-stamps as it likes (a run is any list of
messages). It cannot forge a signature: `Log.Unforged` (a hypothesis, never an axiom) says
every message carrying an honest key was signed by it.

- Item 1, `Accounts.Log.names_unique`: in every reachable state no two accounts hold one
  name, current or earlier (renames included); `names_valid`: every name held stands (`StandingName`).
  Limits: `names_at_most_six` (a name and at most 5 earlier ones; renames 30 days apart),
  `requests_at_most_five` (open invite requests per member).
- Item 2, `Accounts.name_safe`: a `Name` (a byte list with a proof of `StandingName`) holds only
  `a-z`, `0-9`, `-`: no `/`, `\`, `.`, NUL or any other byte special to a path, a page, a URL
  or a shell, never empty, `.` or `..`, never starting with `-`. `ValidName`, the rule for a
  new name (reserved words, and no stem such as `admin` or `c0mmonty` anywhere:
  `validName_no_stem`), and `StandingName`, the looser rule a name in the log keeps
  (`ValidName.standing`; `Log.Admit` adds a message only when it is `Fresh`), are the predicates
  the extracted Rust `username::valid` and `username::standing` are proved to decide. Passwords are not modelled yet (no
  sign-in).
- Item 3, `Accounts.Log.worker_cannot_give_name`: an honest key's account holds a name only
  if that key signed a claim or rename of exactly it (`holds_signed` without the signature
  hypothesis). `run_frame`: an account none of whose messages was applied keeps its names;
  its admin flag changes only by an applied approval the owner signed (in the Rust also by an
  admin's Demote or Remove, never of the owner: `log.apply_own_key`)
  (`admin_needs_owner`: from the empty log an admin is the owner, i.e. the first account, or
  the owner approved it). `owner_is_first`: the owner is the fleet's key while there is no
  account and the first account's key from then on, for good ("owner" only means whoever was
  first). `first_invites`, `first_claim`: before any account at most one invite is open (a new
  first invite replaces the last), and the first claim leaves none, so no invite the fleet's
  key signed outlives the first account. The rules would let the fleet's key claim a name
  itself; the users Worker and every client refuse anything it signs but invites
  (`wire::verify`), so in a served log the first account is an invited key. `applied_increasing`, `applied_once`: per key the applied sequence
  numbers strictly increase, so a replayed message never takes effect twice.
- Item 4, `Accounts.Wrapping.files_need_way` (`Accounts/Wrapping.lean`): key wrapping,
  symbolic (Dolev-Yao, as `Storage.Generations`): a secret is learned by holding it, opening a
  seal addressed to a secret known, or deriving it from secrets known. Ways in are a device's
  key, a security key's or passkey's answer (hmac-secret, PRF), the password and the recovery
  key; the generations, files and the key pairs made from those answers (and from OPAQUE's
  export key) are the account's other secrets. With every seal of an account's secret
  addressed to one of its secrets (`SealedWithin`) and every derivation of one taking one in
  (`DerivesWithin`), whoever opens one of its files holds one of its ways (`needs_way` for any
  of its secrets). `others_cannot_open`: holding every secret of every other account, every
  admin key, every box's, the Workers' and Cloudflare's secrets, and everything stored, opens
  none. `honest_within`, `honestD_within`: what clients write and derive meets both hypotheses
  whatever else is stored, as long as it seals no account's secret. `device_opens`,
  `authenticator_opens`, `password_opens`, `recovery_opens`: each way does open the current
  files. Assumed by the shape of `Knows`: ideal sealing and key derivation. Not covered:
  guessing (a guessed password is a held way; guesses at the Worker are `Accounts.Guess`, a
  Worker that turns can guess offline against its OPAQUE record, which the strength rule
  answers), sharing and organisations' MLS keys (not built), revoked devices (item 5).
- Item 6, `Accounts.BoxOwners.view_independent` (`Accounts/BoxOwners.lean`): ownership is a map
  from boxes to accounts. An observer sees, per box, its public facts and health (no owner
  field) and its "this box is mine" record sealed to the owner's devices; a member also opens
  the records of its own boxes; the Worker also sees every account's limit
  (`max granted contributed`). Under `Hiding` (as `Storage.BoxView`: a sealed record shows
  only its length) and `FixedLen` (a record has one length whoever owns the box), two
  ownership maps give an observer the same view when they agree on which boxes the observer
  owns and, for the Worker, on every limit. `swap_invisible`: permuting owners, the
  observer's account fixed, changes nothing outsiders (the public, Cloudflare, admins, boxes)
  or members see. `worker_view_when_granted`: nor what the Worker sees while grants cover what
  boxes give. Finding, `worker_sees_contribution`: otherwise moving a box changes the limit the
  Worker sees, so the Worker learns how much an account's boxes give.
  `slots_independent`: the storage Worker's list as built (`mine-list`,
  core/storage/store/src/mine.rs), each owned box's sealed record in the order of random slot
  ids and nothing beside them, is the same whoever owns which box.
  The view is what the module defines it to be, and the theorem says no more: facts carry no
  owner by construction (the `public-facts` check holds the real files to it). Not covered,
  and not true as things are built: large files put one data piece in the owner's home, named
  by one of the owner's boxes (`place::local_first`), so boxes and the repair Worker, which see
  where an account's pieces are, can see them gather in that home. Removing a box drains its
  owner's pieces off it (docs/design/storage.md, Removing a box): boxes keep pieces by owner
  space, so the removed box, and boxes the pieces go to, see whose pieces leave it. Nor is
  which device reaches which box (the relay, a house network) modelled, nor time: a slot is
  written from a device's address, and an account's slots are all sealed again together after
  a revoke, which links them. And the model gives every box an owner: as built, only boxes a
  member added have a record, so the list's length says how many boxes are on accounts.
  Item 6 is privacy only: who may write records is not modelled (a device that has left, a
  Worker hiding or replaying records, strangers taking slots); those rules are the code's and
  its tests' (`core/storage/store/tests/mine.rs`, the storage Worker's tests).
- Item 7, `Accounts.Limits.never_above_limit`: with anonymous one-unit upload tokens issued
  only within the limit and taken once each by boxes, what boxes hold for an account plus
  its unspent tokens never exceeds its limit, whatever is replayed. `stored_ge` (usage counts
  spares), `capacity_fits` (the files shown as fitting do fit), `limit_ge_contributed`,
  `shared_covers` (equal rounded-up shares cover a shared organisation's storage).
- Item 8, `Accounts.Organisation.guest_changes_nothing`, `guest_never_writes`,
  `guest_can_read`: a guest's requests other than leaving change nothing. `left_cannot_open`:
  keys are modelled as epochs, moved on whenever someone leaves or is removed, and handed to
  the members of each moment; after `k` leaves, every epoch `k` was given is below the
  current one, the epoch never goes back, and until `k` is added again `k` gets no keys.

- Roles (`Accounts/Org.lean`): `only_owner_makes_owner` (every owner after a step was one
  before, or the request was an owner's), `admin_cannot_demote_owner` (a request by a
  non-owner leaves every owner an owner, so admins never demote or remove one),
  `no_self_promotion` (nobody raises their own rank), `last_owner_stays` (the last owner is never
  removed, demoted or let go; ownership moves otherwise only by succession). Writes against reads:
  `demoted_cannot_write` (a guest's signatures stop counting as writes at once),
  `guest_writes_refused`, `role_change_keeps_epoch` (no read-key change for a demotion;
  `left_cannot_open` covers leaving).
- Guests (`Accounts/Guests.lean`; games.md, Guests): a guest's step keeps the things, the
  invites and the chip-ins (`guest_step_keeps_things`, `guest_invites_nobody`,
  `guest_chips_in_nothing`) and grants only itself (`guest_grants_only_itself`); accepting needs
  the link's secret and the record alone changes nothing (`accept_needs_secret`,
  `record_alone_not_enough`); a revoke is immediate and the guest stays out until they take a
  new link (`revoke_is_immediate`, `revoked_stays_out`); every grant was made by a member to a
  non-member (`granted_kept`). Guests take usernames from the members' namespace: no two
  holders of a name, a name held stays held, so a member never takes a guest's name after
  (`names_unique_kept`, `name_kept`, `name_stays_its_holders`, `claim_of_held_refused`), and an
  invite holds no name, only the guest's accept takes one (`invite_takes_no_name`); every
  guest holds one (`guests_named_kept`); the member's invite is enough, no admin
  (`accept_needs_no_admin`); and no step closes a guest but its own close or an admin's remove
  (`guest_stays`). There is no cap on a member's guests (decided 2026-12-19, David); a
  removed member's open links go with them and grant nothing (`removed_members_invites_gone`,
  `accept_by_members_invite`). `commonty-accounts-guests`'s property test holds the same on the code, and
  `commonty-accounts-core`'s log tests the names.
- The order of an access record (`Accounts/Order.lean`): the users Worker signs each change's
  place, and devices and boxes take a history only with those signatures, what they kept
  winning at its own indexes. With a Worker that signs one change per index, any two
  histories anyone takes agree wherever both reach (`comparable`, `takings_agree`), a holder's
  kept history stays the start of what it takes (`takes_keep`), and two signed changes at one
  index are the Worker's own two histories (`two_words`).
- Boxes do not learn who reads or writes shared content (`Accounts/WhoHidden.lean`;
  shared-content.md, Who reads and writes). A box's answer depends only on what it sees of a
  request, never on who sent it (`blind`). With the gate the users Worker makes from its current
  state: a write a box takes rests on a ticket issued to a way that can write now, whenever it
  was issued (`only_current_writers_write`; `only_owners_delete`), given the Worker's keyed
  digest of the writers is collision-free; a read a box takes is signed with a reader key whose
  holders at its naming can all still read (`only_current_members_read`); so a way that can no
  longer read or write gets neither taken, whatever keys and tickets it kept
  (`revoked_way_loses_both`), and a removed member holding only old epochs' keys reads nothing
  (`removed_reads_nothing`). The Worker names a reader key only from a current writer proving
  it, never an earlier generation, and a later one once a way it reached is gone
  (`reader_named_by_current_writer`, `never_back_a_generation`,
  `lost_way_needs_next_generation`), and, with a key's holders exactly its MLS group's ways, a key
  a removed way holds is never named again (`removal_forces_new_generation`); an old epoch's ticket takes nothing
  (`removed_writes_nothing`); a ticket registers once at a box until it expires
  (`registers_once`).
- Items 9 to 12, access (`Accounts/Access.lean`): the record of `access::act` (roles by
  `Accounts.Organisation`'s rules, teams, grants of a rung up to Manage on everything, a
  service or a thing, key sets with one epoch counter that only goes up), checked as `change`
  checks and applied as `act` applies: the change, a fresh epoch for every set someone in
  `affected` stopped reaching (`bump`, `move_epochs`), a thing's set dropped when its last
  grant goes (`freeUnused`), sets made at fresh epochs for things someone now needs
  (`makeSets`), then every person handed `keysFor`; `got` records each hand-out. Any change by
  anyone, in any order; `Succeed` is modelled as any new roles for the same people (the code's
  is a fixed function of the names log, so this covers it). `Full` and `Exhausted` refusals are
  left out of `step`, so the model takes a superset of what the code takes and every safety
  theorem holds of the code's runs. `Inv` (`init_inv`, `run_inv`): roles listed once, one set
  per place, every epoch held or handed out below the counter, grants at most Manage, and every
  set a service's or a thing's with a grant on it.
  - Item 9: `holds_iff` (a person holds a set exactly when the record is open and their role,
    or a grant to them or a team they are in, covers all of it), `keysFor_spec` (`keys_for`
    gives exactly the sets held), `given_reached` (every hand-out in any run happened in a
    state of that run where `keysFor` gave that set at that epoch), `keys_inside_service` (no
    role and grants only inside one service: only that service's set and its things' sets).
  - Item 10: `lost_in_affected` (whoever stops reaching a set in an accepted change, the record
    staying open, is in `affected`: the case analysis over every change), `stop_step` (after
    that change every epoch they were given for the set is below the counter before it, and the
    set is at or above it), `stopped_cannot_open` (through any later run in which nothing grants
    them again (`Quiet`: no Add or Join of them, no grant reaching them), they reach the set no
    more, are given nothing new for it, and every set at that place, the same or one dropped and
    made again, stays at or above that counter), `counter_mono` (epochs never go back).
  - Item 11: `no_self_raise`: no change but `Succeed` raises its signer's rung anywhere
    (`SetRole` on oneself by `Organisation.no_self_promotion`; grants and joins that would reach
    the signer are refused; everything else only lowers). `owner_rung_needs_role`: the Owner
    rung comes only with the owner role.
  - Item 12: `last_owner_stays`: the last owner keeps the owner role through every change but
    `Succeed` (`Organisation.last_owner_stays` on the role part).
  - Room: `keys_le` (sets never outnumber services plus grants), `revocation_never_full` (a
    taking back, Ungrant, Remove, Leave, Part or DropTeam, is never refused for room: `Full`
    is the code's conditions, the actor's window only for sets the change gives),
    `revocation_fits`, `revocation_fits_caps` (an allowed taking back takes at most
    `keys + grants` fresh epochs, so it fits whenever the counter is below its bound by
    `SERVICES + 2 * MAX_GRANTS`). Not modelled: the window's clock (an abstract `windowFull`),
    the org epoch's own overflow on Remove/Leave, team names and `next_team`'s overflow.
  Faithfulness: the model finds people, teams and grants by membership where the code takes
  the first match; they agree because ids, roles and (who, where) pairs are unique in the code
  (`Inv` proves it for roles; teams' ids come from `next_team` and grants are changed in place,
  not proved here). `Reach` (`reach_of`, `reach_level`), the code's fast form of `rung_level`,
  is taken to equal it. New sets are made in the order the needs are listed, the code's in
  sorted order: only which fresh epoch each gets differs.

- Heartbeats (`Log.heartbeat_signed`): an account's last-seen time moves only by its own
  signed heartbeat, at most once a day.
- Succession (`Accounts/Succession.lean`): `successor_spec`, `successor_eq_iff` (the computed
  successor is exactly the rule's), `successor_unique` (deterministic), `successor_not_guest`,
  `successor_active`, `successor_prefers_admin`.

- Name holds at sign-up (`Accounts/Holds.lean`): the Worker's state is the names log, its holds
  and its clock; events are holds, log messages and time, in any order.
  `held_never_taken`: while invite `i`'s hold on a name is live, no claim or rename of it signed
  by another key changes the log; `held_never_held_by_other`: nor can another invite hold it.
  `hold_stays`: a live hold stays until it ends or its own invite moves or claims.
  `one_hold_each`: in every reachable state at most one live hold per name and per invite.
  `hold_short`, `hold_ends`: every hold ends exactly 30 minutes after it was placed and is not
  live after. `hold_again_no_extension`: holding the same name again keeps the hold unchanged.
  `holds_not_logged`: a hold never writes the log. The model checks holds on renames as well as
  claims (the Worker must too). The Worker also drops the hold of an invite that is no longer
  open (a replaced first invite, or every invite at the first claim); the model keeps it until
  it ends, so the Worker frees such a name sooner for invites that can still claim.
- Ways in (`Accounts/SignIn.lean`; item 3 and the Worker half of item 5): the names log is
  abstracted to the keys it names and its accounts. `speaks_for_one_reachable`: every key speaks
  for at most one account. `removed_never_speaks`, `revoked_entries_refused`: a revoked way never
  speaks for its account again, so nothing it signs is taken in. `invite_key_silent_forever`:
  once registered with a root other than its own key, the account's key (the emailed invite's)
  never speaks for it. `revoke_succeeds`: a revoke of a listed way by the root or another listed
  way, with a fresh sequence number, is always taken, whatever the account's size.
  `added_keys_proven`: a key becomes a way only through a step it co-signed (`proven`, the
  unforgeability hypothesis), and only if no account uses it and the names log does not name
  it. `only_own_ways_change`: an account's ways change only through its own key (registering)
  or its root or a listed way.
- Password guesses (`Accounts/Guess.lean`): `no_guess_while_locked`; `lock_after_free` (every
  guess from the fifth locks for at least an hour); `at_most_free_per_hour` (any 6 guesses taken
  span at least an hour, however the attempts are timed).

That a revoked device's cached keys open nothing written later is storage's Revoke proof.

Not modelled: the epoch counter's overflow (`org::act` refuses with `Exhausted`), and that
an organisation always keeps an owner (tested in `core/accounts/core/tests/org.rs`).

# Mail proofs (`Mail/`)

docs/design/email.md, What is proved. `lake env lean Axioms.lean` prints what each rests on:
Lean's standard axioms only.

- Item 1, `Mail.Directory.delivers_to_one_account`: whatever steps happen between two
  deliveries to one address (names tables, aliases made, switched off and on, in any order
  and number, with any arguments), both go to one account. `holds_unique` (every reachable
  directory gives an address at most one holder: a name has no dot, an alias has one, each is
  held once), `holds_mono` (no step takes an address from its holder: a table must keep every
  name for its account, an alias is made only for an address nobody holds, a switch changes
  only `on`).
- Item 2, `Mail.Sealed.stored_sealed`, `never_plain`: every write the hold, the boxes and the
  member's app make (a piece or summary sealed from memory, a member's delivery, a box's copy,
  a drop, the app taking mail in as its own sealed file, a crash) leaves only sealed blobs in
  the hold, on boxes and in storage; plain bytes exist only in the hold's memory. Not modelled:
  that a member's app seals what it delivers (its own choice) and the bytes-level check the
  Worker's and box's tests make (no stored byte string holds the message's text).
- Item 3, `Mail.Stream.open_exact`: with an ideal AEAD (opens exactly what was sealed under the
  same key, nonce and data; no two sealings collide) and a fresh key per message, pieces taken
  from anywhere among every message's pieces open under a message's key only when they are
  exactly that message's pieces, all of them, in order. `open_seal` (an honest message
  opens to itself), `open_is_sealing` (whatever opens is the honest sealing of what it opened
  to). The nonce is modelled as the pair (index, last); `MailCore.stream.nonce_inj` proves the
  Rust's 12 bytes are injective in it.

# Git proofs (`Git/`)

`Git/Tips.lean` models how a branch's tip is chosen from its signed records
(`core/git/core/src/tips.rs`). A record is `(id, seq, prev, settles, live)`; the tip is the record
last in the order "seq, then id" (ids compared byte by byte, so distinct ids never tie:
`Git.Tips.key_ne_of_id_ne`); a record counts only if signed by a signer the account lists, the
predicate `valid`. `lake env lean Axioms.lean` prints what each rests on: Lean's standard
axioms only.

- `Git.Tips.winner_set`, `winner_perm`: the tip's `(seq, id)` depends only on which records are
  held, not their order or how often each is held. `winner_set_eq`: when an id names one
  record, the tip itself is the same.
- `Git.Tips.no_rollback`: for records `S ⊆ T`, the tip of `T` is not behind the tip of `S`.
  Holding more records never gives an older tip.
- `Git.Tips.served_signed`: the tip of the valid records is one of the records and valid.
- `Git.Tips.box_monotone`, `box_signed`: a box that keeps every record it ever checked (what it
  holds grows by the valid records of each batch) never serves a tip behind one it served
  before, whatever batches arrive; starting empty, it serves only valid records it was sent.
- `Git.Tips.reader_monotone`: a reader that accepts an answer only if it is not behind its mark,
  then moves the mark there, accepts only answers not behind its starting mark and each not
  behind every one it accepted before, whatever a lying source sends.
- `Git.Tips.conflict_not_winner`: a conflict is never the tip, nor shares its `(seq, id)`.
- `Git.Tips.next_push_wins`: a push numbered one past the tip it saw becomes the tip.

Not modelled: `next_seq` refusing past u64's end, and that the Rust loops (`id_less`, `winner`,
`superseded`) compute these definitions; the ids' order is any linear order, `Bytes` being the
32-byte lexicographic one.

`Git/Lfs.lean` models Git LFS objects (docs/design/git.md, Large files). The hash is any function;
"no collision among the bytes involved" is a hypothesis of the theorems that need it.

- `Git.Lfs.accept_spec`, `accept_original`: whatever a box answers, the agent keeps only bytes
  that hash to the oid; with no collision among the answers, the object that was pushed.
- `Git.Lfs.serve_spec`: a box serves an object only for an oid a pointer names in a commit its
  served tips reach, and only bytes that hash to that oid and come to the pointer's size.
- `Git.Lfs.stream_prefix`, `stream_whole`: sending the verified parts again, each checked against
  its part hash, gives a prefix of the verified bytes, and all of them when not cut short.
- `Git.Lfs.view_private`: every private record is in storage, so a synced device's view of a
  private repository says private (`Fresh::may_publish`).
- `Git.Lfs.inv_step`, `inv_init`, `inv_run`, `no_plain_private`: with writes in the clear only
  from a view saying public, and going private deleting clear copies from the boxes it reaches,
  after any run a private repository's objects are in the clear on no box except one going private
  did not reach (cleaned when a later run reaches it).

`Git/Names.lean` models repository names (docs/design/git.md, Decided; Rust `name.rs` and
`repo.rs`): a name is shown as typed and kept under its key, the name lowercased (any function in
the model). Creating is refused when a held name has the new one's key, renaming when another
repository holds the new name's key, and a rename to the same key keeps the repository where it is.

| Theorem | Statement |
|---|---|
| `unique` | after any run of creates, renames and deletes, no two of an owner's repositories have one key |
| `find_any_case`, `run_find` | a name in any case finds exactly the repository held under its key |
| `create_refused` | `myapp` cannot be made beside `MyApp` |

`Git/Collab.lean` models issues and pull requests (docs/design/git.md, Collaboration; Rust
`commonty-git-core` `collab.rs`, `protect.rs`, `stack.rs`). Record ids are any linear order; a
write's `ok` is "its signature checks out and its writer's rung allows it", decided by the caller.

- `Git.Collab.unauthorized_ignored`, `never_loses_protection`: a register write counts when its
  author is allowed at its judging index (the users Worker's stamp, or the reader's newest index)
  and its number is 1 or follows a counted write; writes that are not allowed change nothing.
- `Git.Collab.demoted_never_counts`: after a demotion or removal, writes judged from then on
  never count.
- `Git.Collab.next_write_counts`, `next_write_wins`, `first_write_counts`: anyone allowed can
  always move a value on; `no_pinning`: no counted number exceeds the writes held.
- `Git.Collab.winner_set`, `winner_unique`, `winner_exists`, `reg_no_rollback`,
  `box_cannot_forge`: the value is a function of the set held, never goes back with more records,
  and is always an allowed write: a lying box can only withhold.
- `Git.Collab.counter_distinct`: the counter never gives a number twice in a repository, nor 0.
- `Git.Collab.honest_never_disputed`, `thread_unique`: with unforgeable tickets and an honest
  counter no number is claimed twice; whatever the counter does, a reader shows one thread a number.
- `Git.Collab.bypass_only_listed`, `allowed_iff`: a broken rule is passed over only for whom the
  bypass list names, for that rule; a push goes ahead exactly when each broken rule is.
- `Git.Collab.protected_no_rollback`, `protected_served`: tips counted only when they pass the rules
  they name and the reader holds those rules: the served tip passes, and more records never give
  an older tip.
- `Git.Collab.merge_bottom_first`, `strangers_hold_nobody`, `retarget_unstacks`, `approval_sticks`, `approval_stale`: stacks
  merge bottom first, those above move to the merged one's base, and approvals stick to the change.

Not modelled: that the Rust loops compute these definitions (registers and revisions are sorted
once and walked to the first gap), the cap of 1000 allowed writes per author per register (the
rest of that author's are passed over; writes that are not allowed never count towards it), the
byte encodings, and the rules'
own facts (which commits a push brings, who approved): `check` takes the broken rules as given.

Not modelled: that the Rust computes these definitions (pointer parsing is property-tested in
`core/git/core/tests/lfs.rs`); new records being the newest (`hnew`) is the device numbering from
the newest it read.

# Developer settings proofs (`Agent/`)

`Agent/Edge.lean` models the agent's edge (docs/design/agent.md; `app/agent/src/proto.rs` and
`server.rs`): a request named on the wire, the hard allow-list (`parse`, the listed requests by
name and nothing else), the lock's sitting, the programs allowed per service, and the
connections, each opened in a sitting. The app's actions are the listed requests served or an
account action, which only the window reaches.

- `Agent.Edge.edge_never_account`: whatever arrives, the edge never runs an account action;
  `edge_runs_listed`: it runs a listed request of the connection's own service.
- `Agent.Edge.locked_serves_nothing`: locked, nothing runs; `stale_serves_nothing`: a connection
  opened before a lock runs nothing after it; `lock_clears`: locking leaves no approval and no
  connection.
- `Agent.Edge.runs_only_allowed`: a request runs only for a program allowed for its service;
  `risky_asks`: a risky request runs only once the person allowed that very request.
- `Agent.Edge.account_names_refused`: the account actions' own names parse to nothing.

Not modelled: which program is asking (read from the kernel), and the checks of each request's
names and sizes (`Request::check`, unit-tested in Rust).

`Agent/Authorization.lean` models checks at admission and each synchronous backend phase:
unlock epochs, Stop revisions, cancellation during confirmation, pending locks and idle expiry.
Its source mapping names the gate, server, device guard and Git publication checks. These are
model theorems, not extracted Rust or proofs of kernel IPC, threading or external writes;
newly spawned backend work must carry authorization, and an effect already started cannot
be undone by a later withdrawal. `keepLevel` (docs/design/cli.md, Levels): a level chosen with
an Allow is kept only while the program's ticket is live under the remembering lock
(`stopped_keeps_no_level`, `locked_keeps_no_level`, `denied_keeps_no_level`), and the newest
choice replaces any older one, Default included (`newest_level_wins`).

## Recovery contacts (`Accounts/Contacts.lean`; recovery-contacts.md)

The whole of it as one function over everything that can happen in any order: the log's steps, the boxes
and the users Worker giving their parts, what is put in and kept back, changes of key, and time. Messages
late or lost are steps that come later or never; a bad Worker stamps any time and shows each box its own order.
`never_early`: with fewer bad boxes than a majority and **any** Worker, whoever has the whole key has it
because the person opened it or because the contact asked and the whole wait passed since, in real time.
`never_early_worker`: the same with an honest Worker and **any** boxes. `told_never_gives`, `told_stays`: a
box told "no" straight gives nothing for an ask before it, also if the Worker hides the step.
`never_what_was_kept_back`: once a change of key is done, nothing kept back then is opened by any key the
contact comes to have, until the person puts it in again; `never_in_never_opens`: what nobody let in is never
opened at all. `opens_after_the_wait`, `opens_for_the_person`: it does open when it should.

Every guard is a switch, and `without_...` is, for each, a run that breaks the promise with it off and that
the rules refuse with it on. `too_few_took` is the run that says what "done" must mean: the new shares have to be
with so many boxes *that keep their rules* that the others are no majority; each bad box beside a bad Worker
asks for one more. Assumptions: signatures hold, signed times are true bounds, fewer shares than the
majority and two parts of three say nothing, and only the contact has the contact's part. The week before a
naming counts is kept by the log's time alone, so a Worker that lies can shorten it; the boxes' wait, at least 14
days from the ask, stands all the same. No Mathlib.

## Fleet update authorization

`Fleet/Rollback.lean` models authorization, keeping a release and automatic
recovery. It proves that any finite sequence preserves the authorization high
water mark, withdrawn counters and user data, and that an unverified or obsolete
rollback does not change state. Signature verification and applicability are
assumptions represented by `verified`; the model does not prove cryptography,
filesystem durability, data-format compatibility, admin delegation or Worker
rollout behavior. `Fleet/Policy.lean` defines the exact pure policy used by the
CLI and ties its authorization step to this transition model. Aeneas extraction
of `core/updates/core` is proved to implement that policy in
`proofs/code/updates-lean/UpdatesProofs/Policy.lean`, including u64 exhaustion.
The surrounding CLI IO transitions are not extracted: the whole-trace theorems
remain model coverage, while the four pure functions have Rust correspondence.
The transition model assumes the agent executes its rules. It does not constrain
a hostile server that rewrites local state or ignores an order; admin-owned
servers have no special trust, and external participation fencing is not proved
by these local update invariants.

## Rollout waves (`Fleet/Waves.lean`; os.md, Updates in waves)

The alerts Worker lets a wave follow the one before when nine in ten of its weighed boxes
(reachable, and on or trying the release) have been healthy on it for a day, and some box
has proven the release in this wave or one before (`advances`, `waveAdvances` in
`workers/alerts/worker.js`). A box that is offline or has not taken the release is not
weighed, wherever it is in the wave, so it never holds the wave back
(`unreachable_never_blocks`, `not_updated_never_blocks`; any number of them,
`only_weighed_decide`); elapsed time with nothing settled is never success
(`no_evidence_no_advance`). A rollout pauses only on a box seen to fall back or to come
back with something newly wrong (`pauses_only_on_failure`, `never_paused_without_failure`;
`observedFailure` in the Worker): silence never pauses it, and a pause holds until an admin
resumes (`pause_holds`). A box enrolled after the rollout began, and the first wave, go at
once unless it is paused (`new_box_goes`). The model is of the decisions; the reports,
their signatures, storage and the day's timing are the adapter's.

## Photos: dedup never loses an original (`Photos/Dedup.lean`; photos.md, Duplicates)

A library's entries each point at a stored original. Sharing stored bytes with a new upload
needs them read back equal (`upload_same_good`); a new copy goes to a key nothing uses, so a
fingerprint collision keeps both (`upload_new_good`); entries leaving Trash take nothing of
another's (`purge_good`); bytes are freed only when no entry refers to them, counted from the
entries (`free_good`), and freeing stopped after any number of keys keeps the rest
(`frees_good`). So any run of uploads, purges and frees leaves every remaining entry its own
original (`step_good`, `never_loses`). The rules are `Library::place`, `add`, `purge` and
`unreferenced` in `core/photos/core/src/library.rs`.

Several devices with stale views (`Photos/Devices.lean`): a device writes an entry referring to
an original only while it sees no freeing mark on it, and its view is at most `lag` old, so such
an entry was written less than `lag` after the mark (`written_before_seen`). The freeing pass
re-reads storage and frees only `grace` after the mark; with `grace` at least twice `lag` it
sees every such entry (`seen_by_the_freer`), so no original any entry refers to is freed
(`never_freed_while_referred`). The code uses LAG one day and GRACE seven.

## Movies: who sees a library, private progress, converting boxes (`Movies/`; movies.md)

Who sees a library (`Movies/Access.lean`): a person's own library only they see
(`personal_only_owner`); an organisation's, the organisation and accounts holding a rung on it
now, never a guest (`shared_iff`, `guest_never`), and an account whose rung is taken away stops
seeing it (`removed_loses`); the rungs nest (`write_sees`, `delete_writes`). The rules are
`can_see`, `can_write` and `can_delete` in `core/movies/core/src/access.rs`.

Progress is private (`Movies/Progress.lean`): a progress save writes to the saver's own space,
a library change to the library's. Any run keeps every progress record in its writer's own
space (`run_inv`, `private_from_start`), so a shared library holds none (`shared_has_none`) and a
progress record read from a personal space was written by its owner, the only one who can read
that space (`read_only_own`). The code makes a progress record's name only with
`progress::personal`, which the store writes only to personal storage.

Converting boxes (`Movies/Placement.lean`): candidates are filtered by `permitted` (the owner
can see the library; others' boxes only when not opted out and the viewer has room) before any
ranking, so whatever box is chosen is one of those given and its owner can see the library
(`choose_permitted`, `never_stranger`); for a personal library, only its owner's boxes
(`personal_own_boxes`). The rule is `placement::choose` in `core/movies/core/src/placement.rs`.

# Records proofs (`Records/`)

The shared record store (docs/design/records.md). Writes are ordered by Git's key
(`Git.Collab.key`). These are models over sets of writes; that the Rust keeps to them is
tested, not yet proved on the code.

- `Records.removed_no_effect`, `accepted_stays`: writes past a removed writer's cut-off change
  nothing, whatever they carry; those under it stay.
- `Records.merge_any_order`, `latest_one`: what shows depends only on the writes held.
- `Records.checkpoint_eq_live`, `checkpoint_eq_latest`: a checkpoint and the batches after it
  show what all the batches show.
- `Records.deletes_only_covered`, `covered_and_rest`: clean-up deletes only covered batches.
- `Records.uncovered_saw_settled`, `number_past_seen`, `forgotten_stays_forgotten`: once a
  later checkpoint covers every agreement, forgetting deleted and replaced things is safe.

## Projects: the scheduling pass (`Projects/`; projects.md)

The loop rule and the pass (`Projects/Schedule.lean`), over working-day numbers: the team's
calendar numbers its working days in order, so adding working days is addition. The loop rule
sets aside, step by step, the relation with the highest id among those that close a loop
(`pick_on_cycle`, `pick_highest`), with as many steps as there are relations; that is enough, as
nothing kept afterwards closes a loop (`setAside_ends`). Every closed walk of relations has at
least one relation set aside (`loop_loses_one`), and nothing is added (`kept_sub`). The pass gives
each issue, in an order that lists what it follows first, the latest of its "not before" and each
kept predecessor's start plus duration plus lag: a follower starts no earlier than that
(`follower_after`), nor before its "not before" (`notBefore_kept`). The code is `set_aside` and
`plan` in `core/projects/src/schedule.rs`. The code takes one round per strongly connected part at
once, setting aside each part's highest id; a part's loops use only its own relations, so this
sets aside the same relations as the model's one at a time. Not modelled: parents spanning their children, the
calendar's numbering itself, negative lags and manual issues.

## Passwords: emergency access (`Passwords/Emergency.lean`)

The rules each holder of an emergency-access share keeps (docs/design/passwords.md, "Emergency access";
core/passwords/src/emergency.rs, `MemoryHolder`), as a state machine for one holder (the boxes' and the
users Worker's are the same machine over a different kind of time). `released_after_wait`: a share is out
only if it was asked for and the wait had passed by that holder's evidence of time. `refused_never_releases`,
`refusal_blocks_release`, `refused_after_out`: a refusal ends the request for good; from a refusal that came
before the release nothing comes out, and one that came after cannot call it back. `key_needs_both_waits`:
the key is whole only when both holders released, so each waited. `kinds_do_not_mix`,
`boxes_window_cannot_shorten`: the boxes' second Roughtime answer's earliest bound must pass the first's
latest by the whole wait, whatever the windows' widths. Assumptions: the signed times are true bounds on
the time, and the signature on a request or refusal was checked first. No Mathlib; each theorem depends on
`propext` at most (checked with Lean 4.35 alone; `lake build` with the pinned 4.36 and Mathlib has not been
run here).

## Music: who sees a library, private records, rights in a shared library (`Music/`; music.md)

Who sees a library (`Music/Access.lean`): a person's own library only they see
(`personal_only_owner`); an organisation's, the organisation and accounts holding a rung on it
now, never a guest (`shared_iff`, `guest_never`), and an account whose rung is taken away stops
seeing it (`removed_loses`); the rungs nest (`store_sees`, `free_stores`). The rules are
`can_see`, `can_store` and `can_free` in `core/music/core/src/access.rs`.

Private records (`Music/Private.lean`): a person's playlists, history, stars, subscriptions,
stations, settings and queue are written to their own space, a library change to the library's.
Any run keeps every personal record in its writer's own space (`run_inv`, `private_from_start`),
so a family library holds none (`shared_has_none`) and one read from a personal space was
written by its owner, the only one who can read it (`read_only_own`). The code makes those names
only with `names::Personal`, which the store writes only to personal storage; `names::Library`
never names anything under `music/p/`.

Rights (`Music/Rights.lean`): a track's signed versions are folded taking a version only when
its writer held every right its change needs (`actions`: add, edit, trash, restore) both at the
position it names and at the position storage recorded when it took the version in, the named one
never after that nor before the last version taken: a revoked writer naming an old position
changes nothing (`revoked_at_ingest_no_change`, `misplaced_no_change`). Whatever the fold ends on is a version given, written by someone with a role
and Write (`fold_taken_wrote`); a writer without Write or a role, or a guest, changes nothing
(`no_write_no_change`, `guest_no_change`); owners and admins with Write may everything
(`managers_may`); under the default rights a member adds and nothing else (`default_member`); a
right given to named members is held only by them (`named_only`). The rules are `may`, `actions`
and `fold` in `core/music/core/src/rights.rs`.
