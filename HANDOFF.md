# Handoff: testing for transport, feed and the private network

## Purpose and the owner's wishes
Better tests for `core/transport`, `core/feed`, `core/network`, `core/loopback` and the relay: promises with numbers, ranked, each test proving it finds a fault. The plan is `docs/design/testing/network.md`. Added later by the coordinator: a box that goes silent must not hold up reads, syncs, uploads or flood the Cloudflare relay; numbers measured and held by tests. Owner's rules: see `AGENTS.md`; also no releases, no `queue` label, no GitHub runs unless asked, no attribution lines, gitleaks before each push, faults of released versions never in public text.

## Branches and PRs
| What | Head | Base | State |
|---|---|---|---|
| #454 early records | merged | main | done |
| Plan, `converge.rs`, `paths.rs` (first part of #520) | `b6fb73b7` | — | content is on main |
| #520, `claude/commonty-transport-network-testing-p75c8j` | `472ab839` | `batch-fixes-6` | **draft**: conflicts, design choice open |

## Done in #520, not on main
Silent box: reads pass over it in about 1 s; other requests give it up after 5 s; with the relay as another way, one request waits and the rest do not. Also: command line keeps its relay budget across runs; fallback socket backs off; a forwarding fix in the feed hub; the in-process transport breaks streams on close; new tests (cuts and restarts, followers, release v0.46 frames and records, junk at decoders, quiet fleet, paths past a VPN, second interface and lost relay).

Tested on a Linux VM: full storage, storage-net, transport, feed, network and device suites passed before the last two merges of `batch-fixes-6`; after the last, everything compiled and the transport, feed, network, silent-box, store read and device feed tests passed. **Not tested:** VM tests; anything against today's `batch-fixes-6` or main.

## Unfinished: where it stopped, next step
1. A second design for the same silent-box problem is on `claude/commonty-two-devices-batch7-vn6cnc` (`180f2998`, another session, no PR). Choose one for `link.rs` and `remote.rs`. #520's: probes with datagrams, goes on to the relay. Theirs: keep-alives only, no extra traffic, but stops at a silent box without trying the relay for up to 120 s; its margin against one lost keep-alive is unmeasured.
2. Then bring #520 onto main. Main has #686, whose `Connection::heard` returns `Option<u64>` with a default: keep that one, adapt `link.rs` (None: leave the request to its own timeouts), `iroh.rs`, `mem`, `api.txt`. Also conflicting: `remote.rs`, `net.rs` tests, `app/device/src/feed.rs`.
3. Not built: release files for frame kinds newer than v0.46; followers told of changes signalled while two boxes were apart (see below). Not covered: the plain network route for a silent box.

## Traps
- A shared `CARGO_TARGET_DIR` between two trees gave stale builds (a missing method). Use one per tree; do not run cargo in the tree while doc tests run.
- Full suites take 40 to 60 minutes; run in the background. Use `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0` to save disk.
- App-device tests need `libtss2-dev libudev-dev openssh-client`, and first `cargo build --profile test -p commonty --bins`.
- `paths.rs` needs `ip`, `nft`, `unshare`; the kernel used had no dummy links (veth and bridge do).
- `cargo test -p commonty-storage -p commonty-storage-net -p commonty-transport -p commonty-feed -p commonty-network -p commonty-app-device`; `NETSIM_CASES=5000` for more cases; `python3 .github/api.py` after changing public items; `python3 .github/tests/test_units.py` (and `changes`, `layers`).

## Waiting for a decision
- Which silent-box design.
- Should a box tell its followers to resync (`gap`) when a link to another box returns? Now the hourly resync finds what was missed.
- Promises proposed in the plan: direct within 10 s on one network and 30 s across homes; no relay traffic between boxes on one network; a number for a quiet fleet's requests a day.
- One private point, told to the coordinator.
