# Handoff: two people, two devices

**What it is for.** A CI test that uses Commonty as two people with two devices would, on the real services (`tests/devices`, `docs/design/ci.md`, Two devices). A story does only what a person does; a story that fails today is marked red, and a marked story that passes fails the run.

**David's wishes.** Normal pace: one finished feature, one small PR to `main` with its tests, merged by the coordinator when CI is green; second look only if it can lose data, touches keys, or changes a box or live service. Finish before starting. No queue label, GitHub runs only through the coordinator, no new library without David, nothing about released versions in public text.

## Branches and PRs

| Order | PR / branch | Head | Base | State |
|---|---|---|---|---|
| 1 | #522 `claude/commonty-two-devices-test-vn6cnc` | 9fd2452c1 | main | ready, not merged; second look (small box program change) |
| 2 | #1051 `claude/commonty-two-devices-tell-vn6cnc` | ad98be92d | main | ready, not merged; lands alone after the box release |
| - | `claude/commonty-two-devices-batch7-vn6cnc` | 180f29988 | old batch branches | unfinished, no PR; do not merge as it is |
| - | #679 | | | closed, was in batch 7 |

Whichever of #522 and #1051 lands second must set `red: None` for the story "a second device added right after sign-up signs in", or the two-devices job fails.

## Done and tested (locally, no GitHub run yet)
- #522: the app's loops moved to `app/device/src/run.rs` (the window is a `Shell`); CI job `two-devices`. On main: 9 stories green, 4 red as marked; `.github` tests (187) pass; clippy on its own crates clean; app crate tests pass (two need a non-root user). The last commit added two calls to `app/device/tests/hooks.rs`; that test was rerun, clippy was not.
- #1051: the Worker is told of each new account; a late or "try again" answer does not count. New test failed without the fix and passes with it; `commonty-app-device` and `commonty-storage-net` tests pass. Reviewer had asked for the two mends; the new head has not been re-reviewed.
- Not tested: the window walk, Windows, macOS, Android.

## Unfinished
- **Silent box.** The batch7 branch gives up a box silent for 6.5 s (commits a02606d2f, 180f29988): with one box away a file opened in 5-14 s instead of about 100 s or more. #520 (draft, another session) does the same job in another way and keeps the Cloudflare relay as a fallback, which mine drops; only one should land. Next step: decide; if #520, rebase it on main, run the story "files open with one box away" and remove its mark if it passes. My aim was: save sent within 10 s, opened within 15 s.
- Even with my change, a save was sometimes refused once with "storage is busy syncing", and a box already silent at the first dial is still waited for (not measured).
- **Shared file story** is red for two faults in the test world only (boxes get the users service over plain http on another machine; the test device does not switch into the shared space). The fix is in closed, unmerged #693 (branch `two-devices-shared`).
- Other red stories: see their marks in `tests/devices/tests/stories.rs`.

## Build, test, traps
    cargo build -p commonty -p commonty-storage-net -p commonty-mail-box
    sudo unshare --net sh -c 'ip link set lo up && exec "$0" "$@"' cargo test -p commonty-two-devices -- --test-threads=16 --nocapture
- One story: `TWO_DEVICES_ONLY="part of its name"`; keep logs: `TWO_DEVICES_LOGS=dir TWO_DEVICES_KEEP=1`. Needs root, node, and `libasound2-dev` with the app's other Linux libraries.
- Device tests run the command: first `cargo build --profile test -p commonty --bins`.
- As root, `a_sync_that_failed_part_way_is_not_whole` and `a_photo_from_before_chunk_keys_goes_into_an_album` fail (folder modes); they pass as an ordinary user.
- A newer local toolchain's clippy complains in `core/storage` files these branches do not touch: use `--no-deps`.

## Waiting for a decision or second look
#520 or the batch7 mend; second look on #522 and #1051.
