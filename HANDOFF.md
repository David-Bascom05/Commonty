# Handoff: storage simulator

## What it is for
A deterministic simulator for file storage: years of traffic in seconds, the real client and box code, faults, shrinking, a seed for every failure. David's wishes: hundreds of years in seconds; 10,000 walks in about 10 minutes on 16 threads; the simulator, not line-by-line reading, is the gate; fixes to storage belong to the storage owner, not to this work. Public text says what the code does, never how a released version fails.

## Branches and PRs
All `claude/commonty-storage-simulator-ymy1nf*` unless named. Everything is pushed.

| Branch or PR | Head | Base | State |
|---|---|---|---|
| #439, `claude/commonty-storage-simulator-ymy1nf` | ffe6adbc1 | main | draft: conflicts with main |
| #671, `claude/unfinished-pass-not-waiting` | cf0da19df | batch-fixes-6 | draft: change not in main |
| `...-late` (walks by hand, `core/storage/net/tests/late_writes.rs`) | 52276ef18 | batch-fixes-6 | no PR, some tests are expected to fail |
| `...-drive`, `-bf5`, `-fleet`, `-repair`, `-repair-bf5*`, `-repair-relay`, `-save-b6`, `storage-sim-on-stage` | | older batches | experiments and before/after runs, no PR |

Order: #671 is independent and small. #439 comes after the drive is in main.

## Done and tested (on #439's head, on a cloud VM, release)
- `core/sim` (the world: seeds, shrinking, reports, speed; `docs/design/sim.md`) and `core/storage/sim` (`docs/design/storage-sim.md`).
- Real-client walks with several devices, boxes wiped, rotting, off or writing late, a newcomer reading every file; `tests/together.rs`: two devices adding boxes at once.
- The sim and storage-sim suites pass at the head. The storage, storage-core, storage-net and drive tests passed at the last merge with main (5dbaaf0bb), not again since.
- Not tested: `app/tauri/src/walk.rs` after a hand-resolved merge (the app does not build here); anything on a 16-thread machine; `tests/mixed.rs` needs two builds of the command.

## Unfinished, next step
1. #439 onto today's main. The conflicts are mostly from the drive branch (#388, closed unmerged). Best: ask where the drive went (`handoff/files-drive-stage`), then carry only `core/sim`, `core/storage/sim`, their docs, the store's `seeded-chance` and `counted` features (`core/rust.nix` testOnly, regenerate `Cargo.nix` and `api.txt`) and the CI steps. `core/sim` alone needs no drive and could land first.
2. #671: cherry-pick ff9025e86 onto main, resolve `service.rs` and `tests/net.rs`, run the storage-net tests.
3. Not started: the network layer, most "who may read what" checks, `package.nix` for the new crates.

## Build and traps
- `cargo test --release -p commonty-sim -p commonty-storage-sim`; long: `SIM_MINUTES=8 cargo test --release -p commonty-storage-sim --test nightly -- --ignored --nocapture`; also `--test speed` and `--test together` with `-- --ignored`.
- A cargo target directory reaches 35 GB. Clippy on the store already fails on one line in `retention.rs` on main.
- A real-client walk's cost grows with its history, so long histories still run on the mirror.
- Exact replay needs seeded ids, one thread per walk, seeded hash keys, and in `together.rs` a throwaway first run.
- `flush` uploads; only `sync` tells the boxes. A test that expects more after `flush` is wrong.
- A wiped-box walk and its comparison must hold no write back (`on_time`).
- `.github/tests/test_layers.py` fails on #439 because of the drive branch's app statics.
- A case for whoever owns the drive is in #439's description.

## Waits for a decision or a second look
- #439 changes storage client code it carries (can lose data) and #671 changes what a box reports (changes a box): both deserve a second look.
- Private points, told to the coordinator.
