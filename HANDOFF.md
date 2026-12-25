# Handoff: Photos albums, Mail drafts, Mail with a large mailbox

## What it is for, and what the user asked
- Albums: a plus button that opens an album page; making one is never refused or made to wait for a sync; kit parts; every album starts as the person's own and is shared from its page. Do not change how a single photo opens.
- Mail: what is being written is never lost, and a send arrives once.

## Branches and PRs, in landing order
| What | Branch, head | Base | State |
|---|---|---|---|
| Mail drafts, #1063 | `mail-drafts-main` 47944f1cf | main | ready; overlaps #1040 (another session) |
| Albums, device | `albums-records-wip` b0eacadd6 | `claude/core-saves-photos` (#1044), at its old head 1bad8401c | WIP, no PR |
| Albums, screens | `albums-page-main` f334782b5 | `albums-device-main` | no PR; must move onto the device branch above |
| #1080 | `albums-device-main` 0e3e724cf | main | draft, replaced by `albums-records-wip`; do not land |
| #777 | `albums-page` 9ab2b272f | old batch branch | draft, replaced by `albums-page-main` |
| Large mailbox, #637 | `mail-scale` 2c859791a | #676's branch (#676 closed) | draft; needs moving onto main |

`albums-records` (b9d6c3665) is the same tree as `albums-records-wip`. #766 and #651 are closed (replaced).

## Done and tested
- `albums-records-wip`: photos-store 42 tests; photos-core; photos 52 of 54 (one refuses root and passed as `nobody`; one is the Undo case below); Clippy; `.github/api.py --check`; Photos walk (96 screens) with the door test.
- `albums-page-main`: page tests, web checks, Photos walk (98 screens), on top of #1080's device code.
- #1063: see its text.
- Not tested: anything against app-v0.14 itself; touch on a real phone; sharing against real boxes.

## Unfinished, and the next step
1. #1040 (8fa03dd16) and #1044 (bdabc3c74) have new heads. Move the one commit of `albums-records-wip` onto the new #1044, then run `an_undo_before_the_removal_is_sent_keeps_the_album_on_both`. It failed on the old stack (the album is there after Undo and gone once sent); it needs the saves owner's change in #1040 that a save after a waiting removal counts as new.
2. Its details records (`photos/ad/`) are in #1044's short record of changes (`Since`) on this branch, not in #1044 itself.
3. Move the screens commit onto it. Screens still to add: show `earlier` (the descriptions set aside) from the album page's "…" menu.
4. The stack is main, #1040, #1043, #1044, albums, screens: five deep, over the limit of four.

## Traps
- Commands: `cargo test -p commonty-photos-store -p commonty-app-photos`; Clippy `cargo +1.100.1 clippy --all-targets -- -D warnings`; `.github/{api,layers}.py`, `.github/tests/test_{unread,web,checks_run}.py`; walk, in `app/`: `UI_AGENT=0 WALK_SECTIONS=photos xvfb-run -a ./check-native-ui.sh ../target/debug/commonty-app <dir>`. Without `UI_AGENT=0` allow over 8 minutes.
- Two tests refuse root: run the test binary with `setpriv` as `nobody`, `COMMONTY_CLI` set.
- Walk step scripts share one scope: wrap a `const` in braces.
- Saves are written to disk a moment later: do not inject faults by editing their files.
- A device's first refresh rewrites its whole photo library; take size baselines after it.
- #637's mailbox times were measured before its last rebase.

## Waiting for a decision or a second look
- #1063 or #1040 first for Mail drafts; the second must take in the first and keep #1063's send code.
- The albums rebuild needs a second look (it can lose albums). The review's points are covered by the two-device tests in `app/photos/src/e2e_albums_saved.rs`.
- One private point, told to the coordinator.
