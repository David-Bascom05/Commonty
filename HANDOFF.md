# Handoff: Commonty Records, the shared database

`core/records`: one store for small typed records over Commonty storage, for every app. **No app
uses it yet.** Design: `docs/design/records.md` and `paged-lists.md` (on the branches).

## The owner's wishes and decisions
- One finished feature = one small PR to main with its tests; finish before starting.
- A sync never blocks anything. Saves go through core; apps keep no only copy.
- No new library without the owner's yes (cargo-fuzz asked, not answered; proptest meanwhile).
- No app moves to Records without telling the coordinator.
- Commits by the owner's git identity, no attribution lines; no queue label; no GitHub runs.

## PRs, in landing order (all ready, open, unmerged; main merged in at b3588956f)
| PR | Branch | Head | Base |
|---|---|---|---|
| #661 paged list | paged-lists-code | 5b4b1b1c6 | main |
| #540 store | records-journal | 35093515f | main |
| #682 checkpoint in paged lists (needs #661 too) | records-paged | 04c29cbec | records-journal |
| #699 pages on disk | records-disk | 6ba79da7b | records-paged |
| #702 no waiting on sync | records-nowait | 921595ea4 | records-disk |
| #818 many changes per upload | records-batch | c7ea68572 | records-nowait |
| #831 joining again | records-rejoin | 6a3874b58 | records-batch |
| #837 read-only guests | records-readers | 7722e2d4f | records-rejoin |

All merge cleanly with main at 499a8ddc4. #446 is closed (replaced by #540). `records-limits`
(5e2be55ec, no PR): parked size limits per member, not to be landed as it is.

## Tested (locally only, no full CI)
`.github` tests, `api.py --check`, gitleaks on every head; Records and box tests on #540 up;
storage tests on #661 and #837. Not rerun since the last main merge: store histories, long
simulator run. Never run: Windows, phone or laptop timing, the split nightly workflow.

## Unfinished (nothing half-written)
1. One store per app and space.
2. Size limit per member: needs the owner's decision (below).
3. Cost limits in `cost.rs` at 1,000,000 entries.
4. A new first box when the first is gone for good (written in records.md, no code).
5. Moving the simulator into the storage simulator; then a first app (Mail inbox was proposed).

## Traps
- #540 alone has faults mended only in #818 and #837: land the whole stack before any app uses it.
- #540 adds a nightly workflow: once on main, GitHub starts runs by itself.
- A first try at member limits failed (history seed 2771): a limited device could not remove a
  departed device's log. A listed device must always be able to; limits come from membership.
- Before an app stands on Records it must call `unsent()`, `dismiss_unsent()`, `Db::recover`
  (a repo test checks) and show conflicts on a screen.
- Release builds take 13-16 GB of `target/`: watch the disk.
- `test_vm_plan.py` fails when a GitHub token is in the shell; run with `env -u GH_TOKEN -u GITHUB_TOKEN`.

## Build and test
    export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0
    cargo test --release --locked -p commonty-records-rules -p commonty-records -p commonty-records-store -p commonty-records-sim
    cargo test --release --locked -p commonty-storage-net --test records
    STORE_SEEDS=2500 cargo test --release -p commonty-records-store --test histories
    SIM_SEEDS=5000 cargo test --release -p commonty-records-sim --test nightly -- --ignored
    python3 .github/api.py --check

## Waits for the owner or a second look
- Size limit per member: a share the space's owner gives each, or one fixed cap?
- Only the first box accepts changes of who may write: kept for now, question taken to the owner.
- cargo-fuzz.
- Second look: #661 (new sealing), #540-#831 (data loss, keys), #837 (access rights).
- Another session's #704 (draft): review posted there, "Changes needed" at 48bc46e1d.
