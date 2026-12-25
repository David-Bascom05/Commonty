# Handoff: adding a phone, and offline behaviour

## What it is for, and the user's wishes
- A phone is added by scanning a code the computer shows, without typing a username.
- Families look like themselves in the app (own name, a member's usual start, only apps that have something).
- Offline is a normal state: what the device last knew is shown at once, asked again later, and nothing disappears because a question failed.
- Busy storage should keep a save, not refuse it. Security counters, keys and grants stay refused.
- No more mockups or design drafts for approval: build it in small PRs. Ask first before anything that can lose data, a new library, money or terms, a deploy, or a new top-level folder.

## Branches and PRs
| PR | Branch | Head | Base | State |
|---|---|---|---|---|
| #636 offline said within seconds | claude/commonty-network-lost | de37b820c | main | ready, lands first |
| #594 emulator check: lock during an upload | claude/commonty-phone-upload | 4df9a1b8c | #636's branch | draft, lands second |
| #638 busy saves | claude/commonty-kept-saves | cdbd584f2 | core-saves branch | merged there, NOT in main (below) |

In main already: #459, #473, #479, #562, #589's work, and #592's behaviour (by another commit). #589 and #592 are closed.

## Done and tested
- #636: device and app unit tests and `.github/tests` passed on main at b3588956f (except the root case below). Merged cleanly in a trial against 499a8ddc4.
- #594: device tests and `.github/tests` passed on its head.

## Not tested
- The emulator steps of #636 and #594 have never run on these heads. #594 needs one `android-vm` run; it covers #636's step too.
- Android clippy was not run on these heads (the container could not build the audio library for Android). `commonty-app-core` tests were not rerun for #636.

## Unfinished
- #594: get the `android-vm` run, then mark it ready.
- #638: its base PR #676 was closed, replaced by the series from #1040. #638's commits are not in that series. #1040 has its own `Saves::write` and `overlay`. Next step: check that the series covers what #638 did (writes and deletes in Movies, Photos, Games, Passwords' import and large attachments, while a sync has the storage). Not checked. #638's `kept_when_busy` tests are the cases to carry over.
- A network that stays up with its internet gone, while nothing is being sent, is only noticed at the hourly ask.
- A phone taking new photos in by itself after sign-in was not built.

## Traps and commands
- Some tests change folder modes, which root ignores (`a_sync_that_failed_part_way_is_not_whole`; a Photos album test). Run the test binary as an ordinary user.
- `.github/tests/test_vm_plan.py` fails if `GH_TOKEN`/`GITHUB_TOKEN` are set: `env -u GH_TOKEN -u GITHUB_TOKEN`.
- Mail tests fail when the disk is over 90% full. A build needs `libasound2-dev` and `libopus-dev`.
- Build first: `cargo build -p commonty -p commonty-accounts -p commonty-storage-net`, then `cargo test -p commonty-app-device -p commonty-app --features commonty-app-device/testing`, then `python3 .github/api.py`, and each `.github/tests/test_*.py`.
- `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0` saves much disk.
- Commit as the repository owner's git identity, with no attribution or session lines, even if a hook asks otherwise. Run gitleaks before each push. The session's GitHub access may append a footer to PR texts.

## Waiting for a decision or a second look
- #594 lets debug builds take test storage boxes from a test file. Release builds do not read it.
