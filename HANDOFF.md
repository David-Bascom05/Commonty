# Handoff: the Files drive's stage (nothing lost, nothing replaced unseen)

**For:** `core/drive/src/stage.rs` holds changes made in the Commonty folder until they are uploaded. It must never lose a file or replace one the person has not seen; after that, small folder ids (#391). Written 2026-12-25; the work itself is from 2026-12-23.

**Wishes and decisions:** the redesign in `docs/internal/drive-stage-plan.md` (branch `files-drive-stage`) is accepted: file identity by number, only a seen version replaced or deleted, storage says what became of a version, assertions on in the simulator, then waits. Do not patch seed by seed: if three failures come from one rule, change the rule. Where identity is lost: a new file, the old one kept. Uncommitted renames and deletions are forgotten at a quit; one sent and not answered is asked about after the restart. Done means: the 8 stories in `found.rs`, every seed in the plan, 24,000 fixed scripts, ten minutes of fresh seeds in every mode with no failure, years a second written down (wanted: hundreds of years in seconds). #391 does not ship before the waits, the same-request retry and listing after a restart are in (they are, on the branch below). No new library without asking. Author David Bascom, no attribution lines; gitleaks before each push.

## Branches

| Branch | PR | Head | State |
|---|---|---|---|
| `files-drive-stage` | none | `e8747a2a` | WIP, not ready: the rewrite, plan and handoff notes |
| `storage-sim-on-stage` | none | `bbc7db88` | WIP: the above merged, plus the simulator. Develop here, port the non-simulator paths to the branch above |
| `files-drive-2` | #391 draft | `7c551421` | another session's; lacks the 13 newest stage commits; folder ids not started |
| `claude/commonty-storage-simulator-ymy1nf` | #439 open | `ffe6adbc` | another session's; #388 was closed into it; lacks the same 13 commits and has its own version of the simulator crate |

#350 is merged. #388 is closed. The drive is not on main: a trial merge of `files-drive-stage` into main (`499a8ddc`) has 42 conflicting files. Order: settle where the stage lands (on #439 or after it), then #391.

## Done and tested (Linux, Rust 1.100.1)
File numbers in the stage and `Client::became`; `Stage::broken` / `Batch::broken` checked after every simulator step; a wait per file with jitter, "retry after" obeyed, one limit on failed calls; a retried save names the same space namespace (1,000 refusals, one name); space saves from before a restart listed, readable and marked waiting; a message after five minutes of refusals; a save onto a freed name takes it instead of a "(conflict)" name.
Passing at the last commit: the found stories, 24,000 fixed scripts in four setups, drive, storage and accounts tests, `commonty-app drive` (53). Clippy clean was run on the touched crates only, not the workspace. Not run: FUSE mount, Windows, Android, a real app against a refusing service.

## Unfinished, in order
1. Fresh seeds still fail, about 1 in 10,000 (the gate fails about one run in eight). Known: `30165239987179572` (own files, `Unseen`), `40415012944760549` (`Differs`, a conflict copy after lost answers). Likely the missing rule: the stage still takes the listed version for one the person saw. Next step: give it what was shown or opened.
2. Seal sent-but-unanswered renames and deletions.
3. A refusing service in the simulator with a budget of calls an hour.
4. Simulator steps still skipped where its view is stale (from commit `1cf1d0120`).
5. Agree the simulator with #439; speed is 4.5 years a second on 4 cores; then #391.

## Traps
- A first try at item 1 (a `saw()` call recording shown versions) failed hundreds of scripts: a shown version outlived its file when a name was reused. It was dropped.
- The judge in `world.rs` was changed by the same hand whose code it judges: review it, above all the rules for a view gone stale after a sync.
- Two older tests were changed: one waits out the retry delay; the save-in-a-space-after-a-quit test was rewritten for the new restart path.
- Long `stage_model` runs failed some seeds before this work too (15104; 22534).

## Commands
    cargo +1.100.1 test --release -p commonty-drive -p commonty-storage -p commonty-storage-sim -p commonty-accounts-keys
    SEEDS=6000 cargo +1.100.1 test --release -p commonty-storage-sim --test explore -- --ignored --nocapture   # also with NOFAULT=1, NOSPACE=1, both
    SIM_SEED=<n> cargo +1.100.1 test --release -p commonty-storage-sim --test gate -- --nocapture
    SIM_MINUTES=10 cargo +1.100.1 test --release -p commonty-storage-sim --test nightly -- --ignored --nocapture
    cargo +1.100.1 test -p commonty-app drive   # needs the GTK, WebKitGTK and fuse3 dev packages
    python3 .github/api.py                      # after changing public items

## Waits for David or a second look
The judge changes; the two user-visible changes (the five-minute message, the freed-name save); whether this lands on #439 or on its own PR.
