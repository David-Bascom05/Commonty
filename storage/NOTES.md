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
- **"Before removing, check the owner-signed sibling list"** (proof finding 2)
  is done against the unsigned list, plus the full verification above, for
  the same reason.
- **Leases** (proof finding 1) are behind the `Arbiter` trait. `LocalArbiter`
  is in memory, one per client process. The CLI runs every box's round in one
  process, so this holds there; across processes and boxes it needs the
  Worker. A claim names the newest generation of the piece the claimant has
  seen, so a stale view is refused even after the lease ends.
- **Placement never puts two pieces of a stripe on one disk** (David's
  decision, 2026-12-03). With fewer disks than pieces a stripe is stored at an
  effective ratio: k data pieces and the parity that fits, or with fewer disks
  than k, the fewest data pieces that keep the space within the target's
  overhead (one disk: 1+0, one whole sealed copy). `upload`/`flush` re-encodes
  up to the target as disks arrive. A box that is away does not shrink a
  stripe; only a changed target or more disks re-encode. Within the distinct
  disks, regions are spread first, then homes, then boxes.

## Measured targets that are not met, or not measurable yet

- Encrypting and splitting: 1.2-1.4 GB/s, above the 1 GB/s target but with
  little margin when the laptop is busy. Fix: overlap the stages (chunking,
  sealing, packing, splitting) instead of running them one after another, and
  pack in parallel.
- Reading from boxes over a network (house, elsewhere): not measurable, there
  is no network layer. The read path is ready for it: range reads of data
  pieces, nearest-first ordering still to add (holders are tried newest-first).
- Small saves cost ~4 ms each: the catalog is rewritten whole and fsynced on
  every save. Fix: an append-only log of catalog changes, compacted now and
  then. Listing is unaffected (0.7 ms for 10,000 files).

## Not done

- Device approval: a second device is made from the master key
  (`Client::create`); the design's approval by an existing device is not built.
  Every key comes from the master key (proof finding 5), so the recovery key
  recovers everything.
- Repacking bundles whose live part is small: cleanup reports them
  (`worth_repacking`) but does not rewrite them.
- Cleanup waits for every device that ever published a catalog to see a mark;
  a device that is gone for good blocks cleanup of the bundles it might use
  until it is removed, and there is no command to remove a device yet.
- Pins live in the catalog and are published, but a pin only protects another
  device's cleanup once published; the two-round mark (a device stops reusing
  a marked bundle once it has seen the mark, and deletion waits until every
  device has seen it) is what makes offline reuse safe.
- Repair throttling, reads from the nearest pieces, the relay between boxes,
  signed requests between boxes, and the Worker's spot-check schedule (the
  check itself, `spot::challenge`, is built).
- The history alert ("history takes a lot of room").
- Orphan pieces: a retried upload that picked other places leaves the first
  attempt's pieces behind; cleanup only deletes bundles it knows of.

## Where things are

- `core/`: the pure rules (no IO, no unsafe, no outside crates), for Aeneas.
  Property tests in `core/tests/`.
- `store/`: everything else. `tests/client.rs` (behaviour), `tests/crash.rs`
  (a crash at every write step), `tests/sim.rs` (seeded simulation; replay one
  with `SIM_SEED=<n>`), `tests/findings.rs` (each review and proof finding
  reproduced and fixed), `benches/speed.rs`.
- `nix build .#checks.x86_64-linux.storage -L` runs every test;
  `nix build .#storage` builds the `commonty-storage` command.
