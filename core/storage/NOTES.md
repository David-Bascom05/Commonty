# Storage: notes on what differs from the design, and what is not done

## Where the design could not be followed as written

- **Holder lists cannot be signed by the owner.** The security review asked for
  sibling lists signed or MACed with an owner-derived key, covering holders and
  revision. Boxes rebuild pieces without any key (design: "the box doing it
  reads nothing"), so a box cannot sign the list it changes. What is signed by
  the owner: bundle, ratio, sizes, every piece's fingerprint and Merkle root.
  The holder list and revision are treated as hints, never proof:
  - a box checks a sibling by reading its piece header against the signed
    fingerprint, not by asking whether it holds the piece;
  - a box removes its own copy only if the list does not also name it as the
    piece's newest copy, and every piece of the stripe is verified in full on
    distinct other places without it, so a lying place can cost a stripe at
    most the one piece it holds;
  - readers join the holder lists of all valid records instead of taking the
    one with the highest revision.
  A forged list can still cost availability (a liar claiming a high revision
  stops its siblings sending it newer lists). Signing lists with per-box keys
  (each box has a TPM key) would close that; it needs the relay and box
  identity, which are later work.
- **Removing a copy needs the owner's signed keep record** (proof finding 10,
  2026-12-03). Holder lists stay unsigned hints, and the Worker's receipts no
  longer delete anything: with check and delete apart, a Worker signing two
  receipts lost every copy of a piece. The owner's device signs a keep record
  on sync and around `repair`, from its own facts only: its last record and
  copies it checks whole itself, never a receipt or a list. A box drops its
  copy only when the newest record (none older than one it has acted on or a
  sibling holds; boxes refuse an older one) leaves it out and keeps the piece
  at a higher place whose copy checks out, and the stripe stands without it.
  The order is what makes concurrent devices safe; the proof needs nothing
  else. Costs: which copy stays is decided by place number, and a copy above
  the kept one, or one the owner has not seen yet, lingers until the next
  record. A rebuilt copy whose commit failed is no longer deleted. The box
  server takes an owner's keep record only over an older one; siblings and
  the Worker may read it. The Worker skips its check of a committed rebuild
  only when the box serves an owner-signed keep record that leaves the piece
  out there, whose device had seen that very rebuild (each record carries,
  per piece, the newest receipt generation the device read; the Worker wants
  exactly the generation it gave out last), and that is no older than any
  keep record the Worker has seen for the stripe. No clocks: a record signed
  before the rebuild excuses nothing, whatever the device's clock said. The
  generations are information only and never decide which place is kept.
  The device counts a generation only from a receipt that verifies against
  the Worker's key (`commonty-storage worker <key>`, fleet.json's
  storageWorkerKey, kept beside the catalog; with no Worker, its own local
  arbiter's), so a receipt a box planted counts for nothing; with no key
  known it records 0 and the Worker keeps checking. Every device that syncs
  needs the key, or its newer records say 0 and excuse nothing. A box keeps
  its keep record after its pieces of the stripe are gone.
- **Leases** (proof finding 1) are behind the `Arbiter` trait. `LocalArbiter`
  is in memory, one per client process. The CLI runs every box's round in one
  process, so this holds there; across processes and boxes it needs the
  Worker. A claim names the newest generation of the piece the claimant has
  seen, so a stale view is refused even after the lease ends.
- **Placement never puts two pieces of a stripe on one disk** (David's
  decision, 2026-12-03). With fewer disks than pieces a stripe is stored at an
  effective ratio: one piece per disk, as many of them spare as
  fit, min(m, D-1), and the rest data (David's decision, 2026-12-03: safety
  first, over the proportional rule that kept the target's overhead). Proved
  in the model (effectiveSafe) never to lose a spare piece as disks are added
  and to have the most spare any one-piece-per-disk rule can (one disk: 1+0,
  one whole sealed copy; 2+1 on two disks is a 1+1 mirror; 4+4 on 3 disks is
  1+2, on 4 disks 1+3). It costs space until the target is reached. `upload`/`flush` re-encodes
  up to the target as disks arrive. A box that is away does not shrink a
  stripe; only a changed target or more disks re-encode. Within the distinct
  disks, regions are spread first, then homes, then boxes.

- **Compression leaks a little through sizes** (security review, 2026-12-03).
  Chunks are compressed before they are sealed, so a stored size says
  something about how compressible a chunk was. Someone who can mix chosen
  data into a chunk with secret data (a shared document, a shared git
  repository) and watch sizes could probe the secret (as CRIME did). Each
  sealed payload (codec byte, body length, body) is padded with zeros to its
  Padmé length (Nikitin et al., PURBs, PETS 2019; `core::pad::padme`), for
  both codecs: at most 12% more, and a box learns only the top O(log log L)
  bits of a compressed size. That residual leak stays. Old chunks (no codec
  byte) are not padded until they are rewritten.

- **Per-device keys, generations and revoke** (2026-12-03). Each device has
  its own key pair (`device-key`: the X25519 secret; the Ed25519 signing key
  is derived from it; `keys::DeviceKey` is the seam for secure hardware). The
  account is a chain of links on every box (`account`), each naming the
  devices and the owner key generation, and sealing that generation to the
  devices that get it and, when it moves, to the recovery key; a moving link
  also seals the previous generation under the new one. Generation 0 is the
  old master-derived keys, so data from before reads; the chunk-naming key is
  the same in every generation, so dedup and manifests survive a revoke. Each
  bundle records its generation (catalog v4, log v2; older ones read as 0).
  Devices sign stripe and keep records themselves; a record counts while its
  signer is the root or a device the newest link lists. Revoke: a link
  without the device at generation + 1, pushed to every box; records signed
  again; bundles of an older generation rewritten one at a time
  (`core::account::next_rewrite`) by repacking their live chunks, opened and
  sealed anew, into the open bundle, uploaded, then the old bundles marked for
  cleanup. A device that wrote under the old generation before it heard has
  its bundles rewritten at the next sync of any device. A device set up from
  the recovery key (or one from before generations, which kept the master key)
  adds itself with a root-signed link the first time it reaches a box, then
  forgets the key (`recovery-pending` meanwhile).
- **Who may extend the account** (security review, 2026-12-03). Any device of
  the newest link may sign the next; a device cannot sign after its revoke
  link. A box (and the Worker) takes a chain only when it extends the one it
  holds, or when it is a longer branch whose first link off it the root signed
  (`core::account::may_replace`): a revoked device that got onto a box that
  missed the revoke keeps that box until the owner takes it back with the
  recovery key; every other box refuses its branch. The account is never
  deleted; a box keeps its newest head (link count, last link's hash) apart
  and, with the chain gone, takes only its exact extension. A revoke is
  pending until every box holds it: the revoke reports the boxes that missed
  it, status warns, every sync and repair pushes it again. New writes use only
  the new generation meanwhile. `devices recover-account --recovery -` (the key
  on stdin, or `@<file>` a private file; never on the command line)
  takes the account back, from the chain this device holds and checked
  itself, never one a box serves (security review, 2026-12-03): every link a
  box holds beyond it is untrusted, so whoever signed one is removed and
  devices such links added never appear; it refuses when boxes serve more
  than one extension of the device's chain, and shows the devices kept and
  removed, doing nothing without `--yes`. The chain is signed by the root
  from the earliest point a branch leaves it, then a root link moves to a
  generation above every one any branch made (the root, alone, may skip
  generations: no two keys share a number, and a device that used a branch's
  generation keeps its keys) sealed to the devices kept and the recovery key,
  then root links until it is longer than every branch. Everything is
  rewritten under the new generation. Boxes that did not take it are reported
  and pushed at every sync; the boxes pass it to the Worker at their repair
  rounds. Other devices still on the account learn of it from the
  chain itself (it does not extend theirs, and its first link off it is the
  recovery key's): their next sync signs their records again, reads the
  stripes anew and rewrites what they hold under the new generation
  (`SyncReport::resynced`; a `resync` file keeps it across restarts).
- **Boxes with no owner** (2026-12-03). A box keeps every owner's blobs under
  `o/<owner root key>/` (`boxes::Scoped`; clients scope their network stores);
  in an owner's space it takes only what that owner's root or devices signed,
  checked against the account in that space. Who may upload at all is the
  interim allow-list (`owners`/`owners_file`, the box's storage-owner secret,
  one key per line) until accounts' anonymous upload tokens; requests naming
  another owner are refused before anything is looked up, and the signer cache
  holds served owners only. A box that kept one owner's blobs at its top moves
  them into that owner's space when it starts with that one owner. The storage
  Worker relays for every owner in `OWNERS` (beside `OWNER`), keeping each
  owner's account apart; its spot checks look in every served owner's space.
  A box asks for leases per owner (in its signed request), and the Worker
  keeps each owner's leases and keep-record revisions apart, so one owner's
  keep record never excuses another's rebuild. Status shows a device its own
  owner's leases and account; the boxes' health and every owner only to the
  fleet's `OWNER`.
  `commonty storage deploy --owner <key>`, given once per owner (the first the
  Worker's `OWNER`, the rest `OWNERS`), writes the boxes' allow-list one key
  per line; with one owner the secret is that key, as before.

- **This box is mine** (2026-12-04, `mine.rs`): a member's record of a box
  of theirs, 219 bytes (box name, their name for it, added, written, removed,
  signer, signature), sealed under a key derived from the current generation
  to 259 bytes, in a slot at the storage Worker with a random id. The slot's
  key is derived from the generation and the id: the Worker takes a new slot
  signed by the key it names (while there are fewer than 64 plus four per
  box) and a change signed by the key it holds, so no device signs anything
  about a record. A device lists them all and opens what it can; a record
  under an older generation, or signed by a device that has left, is sealed
  and signed again at once. `commonty-storage mine [add|rename|remove]`.
  Removing marks the record; `settle` (each sync, and `mine`) keeps the box
  out of placement (`drained` beside the catalog), drains this owner's
  pieces off it (`Client::drain`), and drops copies there no holder list
  names (a rebuild onto it whose commit failed) once their piece is whole
  where the stripe lists it (2026-12-05: `storage-boxes` timed out on such a
  copy under load). The record stays, marked removed, so
  every device of the account keeps the box out of placement; to anyone
  else it is a record like any other.
  A record signed by a device that has left counts only if this device took
  it while that device was in (`mine-known`, hashes of the sealed bytes),
  then is signed again. `drained` (place and removal time) only grows from
  the Worker's list: a box leaves it only for a live record newer than its
  removal, so a list that hides or replays records undoes nothing, and a
  list that does not read is an error. Costs: claims are not checked
  against enrolment (any member may add any box); nothing proves a new slot
  is a member's, so they are rationed per IPv4 address or IPv6 /56 only, a
  full board pushes out the oldest fresh slot and never a proven one (many
  addresses can churn fresh slots until upload tokens), slots left
  unwritten expire, and the fleet's owner clears a flood (`fleet mine-clear
  --since`); devices write their slots again daily and rewrite a lost or
  replayed record from their copy (`mine-kept`) into a new slot; a draining box
  and its neighbours see whose space empties; a record the member's device
  never took before its signer left is dropped, not kept.

- **Removing a member** (2026-12-05, `net/src/removed.rs`; design:
  storage.md, Removing a member). Boxes and the storage Worker learn it in
  two ways, on purpose. A box erases, so it trusts nobody's word: each
  repair round it fetches the users log from where it stopped and checks it
  whole (`check_log`, the fleet's key and admin keys from fleet.json, as the
  app does), then notes the roots of removed accounts it serves in
  `removed.json` at the piece store's root (never served), with the time it
  first saw each; the file only grows. The piece server refuses those owners
  everywhere (`PieceServer::serves`), repair and the account push skip them,
  and after `removed_grace` (30 days; the box's `removedGrace`) the round
  erases `o/<owner>/` and that owner's staged pieces. The Worker only
  refuses and forgets rows boxes would give it again, so it takes the users
  Worker's signed table (`GET /v1/removed`, NAMES_KEY, through the `USERS`
  service binding, at most every 5 minutes) rather than replay the log in
  JavaScript: a lying users Worker can get a member refused there, never
  erased. "Dropped" means erased: the files are removed from the data
  dataset, nothing kept aside, because an admin removed the member and the
  log never takes it back. There is no restore. Costs: a box with no users
  settings (before its release) learns nothing; the grace counts from each
  box's own first sight, so boxes erase up to a repair round apart; "this
  box is mine" slots are anonymous and not refused (storage.md, Not yet).
  Tests: `removed.rs` units, `net.rs`
  `a_removed_owner_is_served_nothing_then_erased_and_the_other_owner_is_not`,
  the Worker tests, the users Worker's
  `the_removed_table_names_removed_roots_only_and_is_signed_with_the_names_key`,
  and the last part of `storage-boxes`.

## Measured targets that are not met, or only just

- Encrypting and splitting: 1.2-1.4 GB/s on the laptop, above the 1 GB/s
  target with little margin; 0.8 GB/s inside a Nix build on the same laptop
  while other builds ran. The `storage-speed` check holds it against the
  cipher alone measured in the same run, so it catches the code getting
  slower, not a busy machine. Fix: overlap the stages (chunking, sealing,
  packing, splitting) instead of running them one after another, and pack
  in parallel.
- Reading from boxes elsewhere: measured through the relay in the
  `storage-speed-net` VM test, not checked: what a box's upload allows needs
  real links, and the VMs' relay is a local Node process.
- Reading from boxes in the house on real hardware: one transfer measured
  (250 MB/s up, 680 MB/s down); the VM check holds
  reads against plain TCP between the VMs.

## Done since the first night (2026-12-03, second list)

- Device approval: a new device makes its own key pair and a 128-bit one-time
  secret, shown as a code (27 characters of Crockford base32 with a check
  character), which the approver types in full. The request sits on a box
  under a name from the secret's tag: boxes list no join requests, so only a
  device shown the code finds it; a device of an owner the box serves answers
  it once, and only its maker clears it (security review, 2026-12-03). The
  request is MACed with the secret (the approver refuses keys a box changed);
  the approver adds the device to the account and answers with the current
  generation sealed (`crypto_box`) to its key, MACed over its keys, its id,
  the owner key and the sealed bytes. The new device checks the MAC, then that
  the account on the box lists it and its generation is the account's, before
  writing anything. Both devices show the owner fingerprint.
- `devices retire`: cleanup stops waiting for a retired device and its
  catalog is no longer taken in; whatever it never synced is lost.
- Repacking: bundles whose live part is under half are repacked during
  cleanup. Their live chunks are pinned, copied sealed into the open bundle,
  uploaded, and only then is the old bundle marked; deletion follows the usual
  two rounds. A merge prefers a chunk's location outside marked bundles, so
  other devices follow the move.
- The index log (see BENCHMARKS.md), with crash and torn-record tests.
- Stray pieces: an upload records where it writes before writing; pieces a
  failed attempt left where the final record does not put them are deleted on
  the next upload or cleanup, once their box answers.
- History alert: status reports the bytes only old versions use (shared
  chunks count as current) and warns when that is at least 1 GB and half of
  everything (`HISTORY_ALERT_BYTES`, `HISTORY_ALERT_PERCENT`). The box
  alerts get it from `commonty-storage-box status --json` (below).
- Repair budget: `repair-rate <bytes/s>`; a token bucket in the core
  (`throttle`), a minute of traffic saved up at most; a rebuild costs k reads
  and one write. Nearest-first: the `Ranker` trait gives each box a distance
  (flat until the network layer feeds latency); holders are tried nearest
  first, and a whole-bundle read takes the k nearest pieces (`nearest` in the
  core; ties go to data pieces, which need no decoding).

- Keys held elsewhere (2026-12-03, for the app): `Client::open_with` takes a
  `DeviceKey` from the caller (the app's key store) and reads or writes no
  key file: the ring is opened from the account each time, and a master key
  left in `key` or `recovery-pending` is read into memory only until the
  account lists the device (the recovery-key-signed link at the first sync
  that reaches a box), then never read; the caller's owner removes it.
- Saving while locked (`inbox.rs`): each generation has an inbox key pair
  derived from it; the public half sits in `inbox-key`. A locked device
  seals a new file to it (only while its account is still at that
  generation, `core::inbox::seal_gen`) into `inbox/`; `take_inbox` opens and
  saves each item at the next unlock. Items never leave the device sealed
  this way.
  One that cannot be opened is kept under its name with `-held`, said in the
  status and tried again later; those after it are taken all the same.
- `missing.rs`: app 0.13 and before could record an upload as stored while a
  sync deleted its pieces. Each box is asked once which pieces it holds, by
  name; what this device's cache or the pieces left can still make goes up
  again under the same signed record. A file is named in Settings only after
  two whole looks a day apart found it short; a box away ends a look with
  nothing said.
- The catalog at rest, with a held key: `catalog` and each `log` record are
  sealed under a random key in `local-key`, sealed to the device key. A plain
  catalog is sealed at the first `open_with`. The storage command's own
  folders stay plain.
## Done since (2026-12-03, gaps list)

- Speed targets as checks: `store/tests/speed.rs` (ignored in the ordinary
  run), run alone by `nix build .#checks.x86_64-linux.storage-speed`; the
  network ones in the `storage-speed-net` VM test. Each is held against a
  yardstick measured in the same run, with half the margin the laptop showed
  (BENCHMARKS.md).
- Box alerts as JSON: `commonty-storage-box status --json`. Fields:
  `missing_pieces` (the larger of the pieces this box's last repair round
  found no reachable box holding, over the stripes it holds, and the pieces
  the owners' devices count short of their target ratios), `unplaceable_pieces`
  (missing pieces with no box with room to be rebuilt on), `under_target_files`
  (files stored below their folder's target ratio, summed over owners),
  `history_bytes` (bytes only old versions use, summed over owners),
  `history_share` (that against everything stored, 0 to 1), `owners_reported`
  and `owners_served`, `round` (the last round's counts and time, or null),
  `thresholds` and `alerts` (strings; empty when all is well). An alert:
  any missing or unplaceable piece or file below its ratio, an owner whose
  history is at least 1 GB and half of what it stores, no repair round for
  three periods, an owner not synced for a week. The owners' numbers come
  from a `health` record each device signs and puts on every box at each
  sync (`health.rs`); a box takes only one signed by the owner's account.
  Numbers only: nothing names an owner or a file. Costs: a box learns how
  much of an owner's storage is history (sizes, as before, but which part).
- Large files keep a data piece at home (`place::local_first`, proved in
  `verify` and in the model's `LocalPiece`); the owner names the home with
  `commonty-storage own-home <box>`. A box says its total size after its free
  bytes (older ones do not, and then never take the local piece).
- Thinning by change rate (`history::default_policy`): 8 MB or more and at
  least once a week over the last 13 weeks. A burst that stopped 13 weeks
  ago stops counting: the versions it left past 30 days are already thinned
  to one a day; they are not thinned further to one a month.
- Range reads from the nearest pieces: a data piece among the k nearest is
  read alone, else the same 64-byte-aligned range of the k nearest pieces is
  read and decoded (`erasure::restore_data`).
- Simulation: three fleets of 1,000-5,000 boxes in every check (about 20 s);
  `cargo test --release -p commonty-storage --test sim -- --ignored` runs
  more (`SIM_LARGE_SEEDS=<n>`). Healthy stripes are not planned in the large
  runs; every 50 steps they are, and must give nothing to do.

- A device set up from the recovery key that reaches boxes only through the
  relay joins (fixed 2026-12-03; found by `storage-speed-net`). It asked as
  the owner's root, as before, but built on the account the boxes it reached
  held: those of another home may hold an older one, and its new link then
  made a branch the Worker refused (409), so once it used its own key the
  relay refused it. Now it also asks the Worker (`account-now`, signed by the
  root or a listed device; the Worker answers only for owners that key signs
  for) and takes that copy by the same rule as a box's (a valid chain of the
  owner, newer than its own), then tells the Worker its new account at once
  rather than at the boxes' next repair round. Nothing new may add a device:
  links that add one are still the root's or a listed device's, so a revoked
  device gets back in no more than before; a lying Worker can only offer a
  valid chain, as a box can. Tests: `store/tests/relay_join.rs`, the worker
  test `the newest account, for the owner and its devices only`, and
  `storage-speed-net` (devices reach only the other home's boxes).

## Backups (2026-12-20, `store/src/backup.rs`)

Storage for device backups (docs/design/device-backups.md). The engine
(`core/backup`) calls these `Client` methods; all of it is in the member's
personal space, sealed like any file, and nothing new reaches a box.

```
backup_begin() -> SessionId                start an upload session
backup_sessions() -> Vec<Session>          sessions left by a pause or crash
backup_resume(s) -> Session                take one up again (refused once lapsed)
backup_put(s, reader, &Compression)        chunk, pin, dedup, compress, seal;
    -> Vec<ChunkRef>                       the stream's chunks in order
backup_pin(s, &[ChunkRef]) -> Vec<bool>    pin reused chunks (a parent's
                                           unchanged files); false: put again
backup_checkpoint(s)                       the session's chunks as a synced list
backup_abort(s)                            give the session up
backup_commit(s, &BackupId, body, &[ChunkRef]) -> BackupRecord
backup_list() / backup_deleted()           listed / "Recently deleted", no reads
backup_get(&BackupId) -> BackupRecord      the engine's body back, checked
backup_chunks(&BackupId) -> Vec<ChunkRef>  its chunk list
backup_delete(&BackupId, confirm)          confirm: the id typed again ("dev/time")
backup_undelete(&BackupId)                 while it is in "Recently deleted"
backup_verify(&[ChunkRef]) -> ReadBack     read-back from the boxes, per chunk
backup_lost(&[ChunkRef]) -> usize          read back again; what is lost is no longer counted on
backup_size(&BackupId) -> BackupSize       what it takes and what deleting frees
backup_estimate(plain, sample, &Compression) -> Estimate
```

- Where: the record at `.commonty/backups/<device>/<time, 20 digits>` and its
  chunk list beside it (`.chunks`), both ordinary files of the space, so they
  sync, keep history, and are hidden by Files and the drive as the app's
  settings are (the whole `.commonty/` folder; app/tauri `personal_things`).
  The record is storage's envelope (device, time, chunk count, bytes, the
  list's BLAKE3) around the engine's `body`, which storage never reads. Paths
  live only in the sealed catalog: a box sees bundles.
- When it counts: `backup_commit` refuses a chunk the session did not pin,
  then needs every chunk the backup names in a Stored bundle (flushing
  first unless `upload_elsewhere`), puts the record and list, needs those
  stored too, and only then writes both versions in one log record. With the
  app's uploader it answers `NotUploaded` until the bundles are up; called
  again, dedup makes the retry cheap. Nothing lists a backup before that.
- The write barrier for long uploads: a session is a file of its own beside
  the catalog (`backup-sessions/<id>`), each put appending the chunk ids it
  is about to rely on, flushed before the dedup check, as `put` pins. It
  survives a crash: a note torn by one is cut off before the next is written,
  and damage before the end is an error, so cleanup frees nothing until the
  session is given up or its file is 14 days old; `backup_resume` takes it up; a session nobody touched
  for `SESSION_LAPSE` (14 days) stops pinning, and resuming it is refused (a
  new session re-puts, and dedup skips what is still stored). These pins are
  not in the catalog's `pins` (a terabyte is a million chunks; the catalog is
  saved whole), so other devices learn of them two ways: `backup_checkpoint`
  writes the session's chunks as a list at `.commonty/backups/.uploading/`,
  which every device's cleanup reads; and in between, the device never
  acknowledges a cleanup mark (`condemned`) on a bundle holding a chunk it
  still needs. That second rule is new for every mark: `sync_take` used to
  acknowledge them all at once, and now acknowledges only bundles where
  nothing it knows of (versions, pins, backup lists, its sessions) has a
  chunk living. A bundle another device marked while a session held it
  stays marked: its chunks are read as before but no longer reused, so the
  next backup uploads them again and the old bundle goes. Cost: a long
  upload without checkpoints can be uploaded twice in part.
- Cleanup: `gc` runs `backup_expire` first. What is still used is one question
  with one answer, `live_chunks`: kept versions, every backup's chunk list
  (every version not forgotten under `.commonty/backups/`: listed, recently
  deleted, and uploads in flight on any device), pins and sessions, joined by
  the proved `gc::live_set`. `gc` asks it again just before freeing;
  `reencrypt`, and a device before it gives its word on a mark, ask it too. A
  list that cannot be read is an error, and frees nothing. So a sync may read a
  list from the boxes, when another device marked a bundle and the list is not
  here yet. History thinning skips the backups folder.
  A device on a release before this one does not read the lists, but no
  longer frees their bundles either, as long as one device of this release
  holds back its acknowledgement; all devices should still be updated.
- Deleting: deleted versions of both files, synced like file deletions, so no
  device brings a backup back. A backup stays in "Recently deleted"
  for at least 30 days, by two counts that must both be over. Each device counts
  the days it has watched a deletion wait (`backup-deletions`, a file of its own;
  a look at each sync; core `waiting.rs`), at most three for the time between two
  looks, and lets go at 33 (`held.rs`, one function for every app's deletions). A clock put right once on the way costs nothing, and
  a device that rarely looks lets go later. And 30 days must be over since the
  date the deletion carries: one that lies ahead keeps the backup until then.
  It goes only right after a sync that heard every box and read every other
  device's catalog (`SyncReport::whole`), since any of them may hold that it was
  put back; other devices' lapsed uploads likewise. Then `backup_expire` forgets both
  paths (synced as forgotten versions), and cleanup frees what nothing else names.
- Compression (`crypto::Compression`): `Default` is today's level 1 with a
  sample, for every other caller. `Fixed(n)` and `Adaptive` (an
  `Arc<crypto::Adaptive>`, made with the upload rate and the threads the
  backup may use; `set_upload_rate` as it changes) probe at level 1 over the
  whole chunk, store it raw under 2% saved, else compress at the level, and
  decompress and compare before sealing (a mismatch stores it raw).
  `Adaptive` picks the highest level from 3 to 19 whose measured speed on
  those threads stays ahead of the upload; levels not measured yet come from
  the laptop's table scaled by the last measurement. Same codec byte, same
  decoder: chunks from before read as ever.
- Read-back (`backup_verify`): never the device's cache. Every piece of each
  bundle is fetched from the boxes and checked against its signed
  fingerprint, the bundle decoded from those that pass, each chunk opened and
  held to its keyed name (for personal storage that name is the commitment to
  plaintext and key; storage.md, Key hierarchy). Per chunk `Check::Ok` or
  `Failed`, and every missing or bad piece even when the chunk decodes. A box
  that did not answer makes neither: `Check::Unknown` and `unknown_pieces`.
  It reads whole bundles, so a check of a few chunks costs their bundles.
- Lost chunks (`backup_lost`): a bundle that every box answered for and that
  still cannot be made whole gets cleanup's mark, without this device's word on
  it. So no save or backup reuses what sits there, a copy put again wins on
  every device (`Catalog::merge`), and `gc` deletes the old bundle only when
  nothing names a chunk there, as ever. What still opens here goes up again.
- Sizes: `backup_size` sums sealed sizes times each stripe's (k+m)/k, and
  what only this backup names (`freed`, reading every other list);
  `backup_estimate` compresses a sample chunk by chunk as the level would
  and scales it, at the backups folder's ratio. Dedup is not estimated.
- Tests: `store/tests/backups.rs` (the device-backups threats' storage tests,
  the compression tests, a crash with another device's cleanup during an
  upload, sizes). Model: `proofs/model/Storage/BackupGC.lean`.
- Not done: repacking backups' low-level chunks at 19 when idle (the doc's "Later").

## Not done

- Cleanup waits for every device that is not retired; there is no expiry, so
  a lost device must be retired by hand.
- `LocalArbiter` and the repair budget live in memory, per process (the
  Worker is the lease arbiter in the fleet).
- Packing git repositories' objects together (storage.md, Later): bundles
  have no kind, and a repository saved at once already fills its own bundles.
- The Worker's boxes list carries no signed date of its own, only each
  box's binding time: a box counts the list for a day after it last heard
  and checked it, by its own clock (net/src/listed.rs). A list-level signed
  timestamp waits on trusted time (the foundations work), which it depends on.
- The storage Worker is not deployed; the box report reads
  `commonty-storage-box status --json` (OS side).

## Where things are

- `core/`: the pure rules (no IO, no unsafe, no outside crates), for Aeneas.
  Property tests in `core/tests/`.
- `store/`: everything else. `tests/client.rs` (behaviour), `tests/crash.rs`
  (a crash at every write step), `tests/sim.rs` (seeded simulation; replay one
  with `SIM_SEED=<n>`), `tests/findings.rs` (each review and proof finding
  reproduced and fixed), `benches/speed.rs`.
- `nix build .#checks.x86_64-linux.storage -L` runs every test;
  `nix build .#storage` builds the `commonty-storage` command.
