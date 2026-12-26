# Testing storage on the boxes

Covers `core/storage` as a box runs it and `workers/storage`. The storage
simulator (`storage-sim.md`, on its own branch) covers the client and repair
against stores in memory; this page is about what it cannot show.

## The three biggest holes

1. **No test ever lost an unflushed byte.** Removing any of three flushes from
   the box's write path left every crash test green. Now held (item 1).
2. **Old and new side by side.** Boxes update one at a time, and nothing ran a
   released box against this tree's box, over the wire or over one disk. Now
   held (item 4).
3. **Promises about time are not held.** Repair "in 10 minutes" became about
   26 hours with every test green.

Built first: a power cut and a failing disk under the real box store
(`core/storage/store/tests/powercut.rs`, `powercut_commits.rs`), then released
boxes beside this tree's (`tests/storage/released.py`).

## 1. Promises

| # | The box never… | Written in |
|---|---|---|
| D1 | loses a value it answered Ok for, through a crash, power cut, full or failing disk | `boxes.rs` (`put`: "whole or not at all") |
| D2 | loses a file when any one home is lost (2+1, one piece a home) | storage.md, Home-loss protection |
| D3 | frees deleted or replaced data before 90 days of signed time | storage-retention-protocol.md |
| D4 | lets repair lower a file's spare count, even interrupted or lied to | storage.md, What is proved, 2 |
| D5 | takes silence for loss: a piece is lost only on the store's word or bad bytes | storage.md, Repair; `boxes.rs`, `Absent` |
| A1 | serves a non-member, or past the account's rung | storage.md, Placement |
| A2 | takes a request twice, or one more than 2 minutes off its clock | storage.md, Repair |
| K1 | holds a key that opens a file, or lets the Worker get a piece deleted | storage.md, Repair |
| T1 | leaves a file with no spare piece unrepaired past 10 minutes of silence (others: about a day) | storage.md, Repair |
| C1 | sends more over the relay than 10 frames a minute and 200 a day a box (device: 10 and 100) | docs/internal/cloudflare-budget.md |
| C2 | holds more than a quarter of RAM; a box under 2 GiB says so and does not crash-loop | storage.md, Bounded hardware work |
| V1 | does harm because a neighbour, or its own disk a moment ago, ran the release before | here |
| O1 | stays quiet: missing pieces, failed checks and repair behind raise an alert | storage.md, Placement and Repair |

V1 was written nowhere before this page.

## 2. Today

| Promise | What really tests it | What tests nothing |
|---|---|---|
| D1 | `crash.rs` stops the writer at declared steps; `retention.rs` `every_write_interruption_…`; `powercut.rs`, `powercut_commits.rs`, `powercut_purge.rs` (new) | ZFS itself; a disk that rots while writing |
| D2 | `placement.rs` `durability_any_m_places`; `home_loss.rs`; `recovery.rs` `synthetic_round_trip_excludes_each_home_…`; Lean `Durability` | |
| D3 | core `retention.rs` `every_reclamation_condition_…`; `store/tests/retention.rs`; VM `tests/storage/expiry.nix` | a box whose clock jumps during the wait (signed time should make it harmless) |
| D4 | core `repair.rs` `repair_never_lowers_spare`; `findings.rs`; Lean `Repair` | |
| D5 | `repair_budget.rs` `a_holder_that_does_not_answer_…`; the simulator's `silent.rs` (not on main) | the daemon's own rounds |
| A1, A2, K1 | `net.rs` (boxes refuse revoked, removed, replayed); net `contract.rs`; `worker.test.mjs` | |
| T1 | core `repair.rs` `urgency_follows_the_spare_count` (order only) | the time itself. `sim-fleet` adds it (`fleetsim/tests/fleet.rs`) |
| C1 | `worker.test.mjs` budgets; `net.rs` `over_the_transport_cloudflare_carries_no_frame`; `workers/budget` | |
| C2 | `repair_memory.rs`, `scale_pins.rs`; VM `storage.py` | |
| V1 | `released.py` (new): released boxes and client beside this tree's (#478 adds a VM test, `storage-mixed`) | the Worker, the relay, the transport, a busy box |
| O1 | `worker.test.mjs` `repair falling behind…`; `status.rs` | that a full disk reaches the owner |
| Worker limits | the local stand-in enforces the relay's budget | Cloudflare's own limits (memory, message and row sizes) |

### Faults in the history

| Fault | Should have caught it | Why it did not |
|---|---|---|
| Repair from 10 minutes to about 26 hours (32 stripes a round, one round in 300 s). Open, #511 | `repair_budget.rs`, `repair_memory.rs` | they call `run_box`, which walks every page; the daemon calls `Repairer::round` |
| A missed answer counted as the whole gap between rounds (#478) | simulation with rounds in time | none existed |
| A failed read deleted a good copy or record (#478) | stores that give no answer | none existed |
| The app's `Reach` answers "no" for retention: 18 trait methods it never passes on. Open, #481 | a wrapper contract test | the trait had defaults, so it compiled. #481 removes them |
| 0.46 boxes take "busy" for a lost piece (#478) | mixed versions | none existed |
| A mixed 0.45/0.46 fleet sent all repair over the relay (`60f23b1`) | mixed rollout with a relay count | neither existed |
| A live box refusing one piece never had it rebuilt (`d00c8b6`) | `findings.rs` | only whole boxes fell silent |
| A full disk lost later saves; fixed on the simulator branch (`1c9d568`), released in 0.46 | `crash.rs` | its faults stop everything; none lets the program go on after a failed write |
| A rebuilding read deadlocked (`fe5c712`) | `net.rs` | it did, as a hang now and then in CI |
| CI ran no test for most flake checks and three crates (`ce5be7b`, `bcba0cb`) | `test_checks_run.py` | it did not exist |

Found by the power cut tests, 1 and 2 fixed since, 3 and 4 open (both in
recovery commits, which no release makes yet), for storage's owner:

1. Fixed: `DirStore::delete` flushed no directory, so a delete answered Ok
   could be undone by a power cut.
2. Fixed: a put sent again after one that failed past its rename was answered
   Ok as unchanged with nothing flushed. A delete sent again likewise.
3. The pin ledger's page directory is not flushed (`PageDir::seal` flushes it
   and its parent, not `pin-pages/`). On a strict disk a power cut after a
   recovery commit can leave the box unable to open at all.
4. A recovery commit that fails after its ledger rename, sent again, is answered
   Ok with nothing flushed. Strict disks only.

On journalling disks (ZFS, as the boxes have) every commit promise held.

## 3. How others test this

- **FoundationDB**: the real code in a single-threaded simulation, with the
  code itself asked to misbehave (BUGGIFY). Its paper reports over half a
  million disk-years in one service without corruption. It cannot see wrong
  beliefs about the file system.
  [docs](https://apple.github.io/foundationdb/testing.html),
  [paper](https://www.foundationdb.org/files/fdb-paper.pdf)
- **TigerBeetle**: seeded simulation that corrupts, misdirects and tears
  writes, never beyond what redundancy can mend, then a second mode that heals
  a quorum and demands progress. The second found a repair that stalled
  forever.
  [VOPR](https://github.com/tigerbeetle/tigerbeetle/blob/main/docs/internals/vopr.md),
  [liveness](https://tigerbeetle.com/blog/2023-07-06-simulation-testing-for-liveness/)
- **S3 ShardStore**: a small reference model beside each part, checked by
  property tests with restarts and disk failures. It stopped 16 issues before
  production; full disks were not covered.
  [paper](https://jamesbornholt.com/papers/shardstore-sosp21.pdf)
- **Ceph**: a thrasher kills, removes and revives storage daemons and fakes
  nearly full disks under load.
  [ceph_manager.py](https://github.com/ceph/ceph/blob/main/qa/tasks/ceph_manager.py)
- **Garage**: Jepsen with clock scrambling, crashes and layout changes; found
  ordering broken by clock skew and reads going stale during layout changes.
  [post](https://garagehq.deuxfleurs.fr/blog/2023-12-preserving-read-after-write-consistency/)
- **Backblaze**: publishes a durability model from drive failure rates, and
  nothing we found about software testing. The model leaves out software bugs.
  [post](https://www.backblaze.com/blog/cloud-storage-durability/)
- **ALICE**: recorded applications' system calls and replayed what a crash
  could leave; 60 crash bugs in 11 programs. `powercut.rs` is this, small.
  [paper](https://research.cs.wisc.edu/adsl/Publications/alice-osdi14.pdf)
- **Failed fsync**: a failed flush can leave pages looking clean, so retrying
  it is not enough (ext4, XFS, Btrfs; ZFS not studied).
  [paper](https://www.usenix.org/system/files/atc20-rebello.pdf)
- **Catastrophic failures**: most came from errors that were reported and then
  mishandled. [paper](https://files.usenix.org/s3fs-public/cdn/osdi14-paper-yuan.pdf)
- **Upgrade failures**: of 123, over 80% would show by testing two consecutive
  releases. [paper](https://www.cs.purdue.edu/homes/yonglezh/pub/upgrade-sosp21.pdf)

## 4. What to build, best first

| # | What | Would have caught | Cost | Runs |
|---|---|---|---|---|
| 1 | Power cut, full disk, failed flush and kill under the real box store (built) | faults 1 and 2 above; any dropped flush on the put path | done | every queue run |
| 2 | The same over the first open after an update from 0.46 (built) | nothing yet: the migration holds | done | every queue run |
| 3 | The same over recovery commits, certificates and a public copy's purge (built; the purge holds every promise) | faults 3 and 4 | done | every queue run |
| 4 | Released boxes and client beside this tree's, on the same disks (built) | a record or request the release cannot read (both put in and caught) | done | every queue run, about 15 s after the build |
| 5 | The repair promise on the daemon's `round()` | 26 hours | in `sim-fleet` already: do not build twice | |
| 6 | Mutation testing of `core/storage/core` (a tool: section 5) | where tests pass with wrong code | 1 day, then slow | on demand |

The three power-cut files take about 112 s on 4 idle cores, and the other
storage tests added with them a few seconds more: at the two-minute limit.
The next test here has to make room first.

Not worth it:

- **A lint for wrappers that drop trait calls.** #481 removes the defaults, and
  then the compiler does it.
- **Cloudflare's size limits in the local stand-in.** A row may take 8 MB and a
  message 32 MiB; the rows that grow (removed members, the policy table) would
  need tens of thousands of members
  ([limits](https://developers.cloudflare.com/durable-objects/platform/limits/)).
- **Jepsen.** The simulators reach the same faults faster and repeatably.
- **Real power cuts or `zinject` in the queue.** Slow, and they need VMs or
  hardware. Worth doing by hand once on the laptop.
- **cargo-fuzz.** It needs a nightly compiler, and the decoders already have
  never-panic contract tests.
- **More Lean proofs for this.** Every fault above was between the model and
  the system calls, or in time, not in the rules.

To delete (David's say; rules forbid removing a test on our own):
`a_box_flushes_all_captured_values_including_health_and_marks` in `crash.rs`
checks that `flushes()`, which only returns true, returns true. It flushes
nothing that `powercut.rs` does not check for real.

The speed limit is already spent elsewhere: `crash.rs` alone takes about two
minutes in a debug build on 4 cores.

### How `powercut.rs` works

The store runs as shipped in a child process under `strace`. Its system calls
are replayed into a model disk, which is compared with the real one so a call
the model does not know fails the test. After each call it builds the disks a
power cut could leave and opens each as a box:

- *journalling* (ZFS, ext4): names survive as a prefix, any flush commits
  them, unflushed bytes may be lost, torn or kept;
- *strict* (POSIX): a name is durable only after its directory's flush.

Then `strace` breaks every call in turn (`ENOSPC`, `EIO`, or the process
killed), one run each. A kill leaves only the disk, so of the calls between
the same two changes one is killed. Proof that it bites: with `f.sync_all()` gone from
`write_whole`, or `sync_parents` from `publish` or `reference`, it fails and
`crash.rs` passes. Two other flushes can be removed unnoticed
(`write_whole`'s `sync_dir`, `capture`'s `sync_parents`): later flushes cover
the same names for these writes. It does not model reordered writes within one
file, bit rot or ZFS's own behaviour.

### How `released.py` works

The storage package of the latest release comes from that release's own binary
cache, pinned by hash (`tests/storage/released.nix`; bump it with each
release). Three boxes on localhost change program over the same disks and keys:
one at a time to this tree, as an update goes, then one back, as a failed boot
rolls back. At every step each file reads back, each box's repair moves and
removes nothing, and new writes are stored; in two mixed states the files also
read with each box stopped in turn. In the
mixed fleet a new box's disk is lost, then a released box's, and repair puts
both back (it does not check which version's box rebuilt). All of it runs
once with the released client and once with this tree's. A software key stands
in for the TPM's. Proof that it bites: a new stripe record version, or a new
request header, each read by this tree and not by the release, fails it. It
found no fault in today's tree. It does not cover the Worker, the relay, the
transport, or a box that answers busy (#478's fault).

## 5. New tools and libraries

No new library. One new program in the tests: **strace** (LGPL-2.1+, about
2 MB, not linked, never shipped). Our own tracer would be a few hundred lines of
unsafe `ptrace`. It is added to the Nix check and the storage workflow.

Item 6 would need **cargo-mutants** (MIT): not added.
