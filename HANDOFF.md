# Handoff: control plane (computers, compute rules, its tests)

**Purpose.** Keep computers' orders, the compute allowance and the controller's handling of them right and tested.

**David's wishes.** One finished feature = one small PR to main with its tests, reviewed by another session, merged by the coordinator; finish before starting; no more batches. Author David Bascom <bascomdavid@gmail.com>, no attribution or session lines. The repository is public: texts say what the code does now. No queue label, no deploys, GitHub runs only through the coordinator. Compute: what control places by itself may use a whole box (less what system and storage need); "My hardware only" reserves at most half of all the member's boxes together; there one VM leaves 25 % of its box's cores free.

## PRs (main was 499a8ddc4)
| PR | head | base | state |
|---|---|---|---|
| #860 box asked by the key it answers on | 02669b7b4 | main | ready |
| #752 unknown figures say so; hour of CPU and memory | 14066c185 | dial-the-carrier (#860) | ready, lands after #860 |
| #999 a refusal stays a refusal | e4d49ad5b | main | ready |
| #1000 a removed box's last stop is recorded | 15df167e2 | main | ready |
| #1028 v0.46 saved state read whole (tests) | f40563783 | main | ready |
| #1032 a stop always happens | 75a311ac1 | main | draft |
| #729 My hardware only, allowance | c8d00e4bb | main | draft, conflicts |
| #633 one copy of a computer, simulator, state tests | afded8567 | testing-control-one-copy | draft, conflicts |
| #619 tests use no pinned address | 43cd7b9b6 | batch-fixes-6 | draft, not in main, old base |

Order: #860, #752; #999, #1000, #1028 in any order; then #1032, #729. Closed as replaced: #526, #627, #632, #639, #758, #862, #867 (each says where its work went). Merged: #715, #784, #961. Local-only commits of the old session were earlier versions or temporary merges; nothing is lost.

## Tested
- #860, #999, #1000, #1028, #752: crate tests; #752 also `compute` and `cargo-nix`. Its `app` check failed only on two screen timing budgets outside its page, as plain main did on the same machine. Its VM test (`compute-storage`) and #860 against a real box were never run.
- #1032: controller, box, app-computers and web tests, clippy, `control`, `control-way-back`. `app` was stopped unfinished.
- #729: controller, core and box tests, clippy. No nix checks.

## Unfinished, next step
- #1032: run `app` on a merge with main; if green (or only the timing steps below), say so in the PR and mark ready.
- #729: resolve the conflicts with main, run `control`, `control-way-back`, `cargo-nix`, `compute`, `app`.
- #633: only "one copy of a computer" (commits 4ef921fa6, 775ce495a) and `core/control/sim` remain. A cherry-pick onto main conflicts widely; it changes the box and controller protocol, so port by hand with tests against the released box. The simulator needs it.
- #619: port to current main as a fresh PR (its guard is `signin::refuse_pinned` in 0e904ee78 and the commits after it).
- Owed: a test of #860 over the whole way (signed placement, box answering on its storage key, page shows numbers).

## Traps and commands
- `cargo test --locked -p commonty-control-worker -p commonty-compute-box -p commonty-app-computers` and `cargo clippy ... --all-targets -- -D warnings` (stable 1.101.0); web: `node --test tests/web/*.test.mjs`. Do not run rustfmt with its defaults.
- `nix build --max-jobs 1 .#checks.x86_64-linux.NAME -L`. `app` takes about two hours: run it alone, compile nothing during the screen walk. On a 4-core VM MoviesSeek, ProjectsStatusPainted and ProjectsBoardLater can miss their budgets; do not loosen them.
- No IPv6 on the cloud VM: one ffmpeg test in `storage` fails there.
- The controller's saved `Kept` record refuses unknown fields: a new stored field breaks rolling back. #1032 therefore stores nothing new; a late success of an earlier order can clear a later failure message.
- gitleaks: `nix run nixpkgs#gitleaks -- git --config .gitleaks.toml --log-opts=origin/main..HEAD --redact .`

## For David or a second look
- "25 % of a box's cores stay free" for My hardware only: #729 and the design page set no such limit. Keep it (add to #729) or drop it?
- Private points, told to the coordinator.
