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
  the new generation meanwhile. `devices recover-account --recovery <key>`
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

## Measured targets that are not met, or not measurable yet

- Encrypting and splitting: 1.2-1.4 GB/s, above the 1 GB/s target but with
  little margin when the laptop is busy. Fix: overlap the stages (chunking,
  sealing, packing, splitting) instead of running them one after another, and
  pack in parallel.
- Reading from boxes over a network (house, elsewhere): not measurable, there
  is no network layer. The read path is ready for it: range reads of data
  pieces, nearest-first ordering still to add (holders are tried newest-first).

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
  everything (`HISTORY_ALERT_BYTES`, `HISTORY_ALERT_PERCENT`). Hooking it to
  the box alerts is later.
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
- The catalog at rest, with a held key: `catalog` and each `log` record are
  sealed under a random key in `local-key`, sealed to the device key. A plain
  catalog is sealed at the first `open_with`. The storage command's own
  folders stay plain.

## Not done

- Cleanup waits for every device that is not retired; there is no expiry, so
  a lost device must be retired by hand.
- Range reads always use the data pieces (that is what makes them cheap); the
  ranking only orders the holders of each piece. A far data piece makes range
  reads slow; reading the whole bundle from near pieces is the fallback.
- The relay between boxes, signed requests between boxes, the Worker (lease
  arbiter, spot-check schedule, alerts): the network branch.
- `LocalArbiter` and the repair budget live in memory, per process.

## Where things are

- `core/`: the pure rules (no IO, no unsafe, no outside crates), for Aeneas.
  Property tests in `core/tests/`.
- `store/`: everything else. `tests/client.rs` (behaviour), `tests/crash.rs`
  (a crash at every write step), `tests/sim.rs` (seeded simulation; replay one
  with `SIM_SEED=<n>`), `tests/findings.rs` (each review and proof finding
  reproduced and fixed), `benches/speed.rs`.
- `nix build .#checks.x86_64-linux.storage -L` runs every test;
  `nix build .#storage` builds the `commonty-storage` command.
