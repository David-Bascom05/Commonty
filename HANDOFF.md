# Handoff: the new Files screen

**For:** landing the new Files screen on main. David asked for it by name and is waiting for it: land what exists before building more. Everything is pushed; nothing is merged. Heads are as of 2026-12-25; main was `499a8ddc`.

**Wishes and decisions:** never force push; new branch and new PR for each old one, the old one closed with a line naming the new. Commit author David Bascom, no attribution lines in commits or PR texts. gitleaks before each push. No queue label and no GitHub runs from the working session; the lander takes the PRs. Commit `87105074c` must never be in a pushed branch. The look check's counts (`web_had.json`) stay untouched. The kit's way of drawing wins, Files' behaviour stays. A sync never blocks, delays or refuses what a person does. No new library, no screenshots in the repository.

## Branches, in landing order (each PR's base is the branch above it)

| PR | Head | Branch | Replaces | State |
|---|---|---|---|---|
| #1060 | `379428ac` | files-2-names (base main) | #764 | ready |
| #1061 | `3b40a1f9` | files-2-folders | #765 | ready, the lander's three points mended; needs their second look |
| #1062 | `30e79a95` | files-2-change | #770 | ready, #1061's mends merged in |
| #1064 | `bf000aeb` | files-2-app | #819 | ready, #1061's mends merged in |
| #1067 | `7091bbb7` | files-2-upload | #823 | draft, all points of the review worked in; second look at 7, 8, 9 |
| #1071 | `60b530fa` | files-2-media | #848 | draft, conflicts with #1067 until step 3 |
| #1074 | `fb2f9960` | files-2-more | #849 | draft, as above |
| #1078 | `1aa19cf0` | files-2-out | #850 | draft, as above |
| #1084 | `7747913a` | files-2-stars | #851 | draft, as above |
| #1087 | `f42719cb` | files-2-paste | #852 | draft, as above |
| #1090 | `1a0877f9` | files-2-touch | #853 | draft, as above |
| #854, #855 | old | claude/files-* | | draft; rebuilt in `files-2-wip-up`, no new PR yet; the new texts are in them |

- `files-2-wip-up` (`2d337f0f`, WIP): everything above with the mends merged up. Inside it, one commit for each PR: media `b30c4c87`, more `eeee478f`, out `37ad6571`, stars `42f36af8`, paste `55dcd9f7`, touch `627fda92`, shared (#854) `9680d000`, grid (#855) the tip.
- `files-2-wip-sharing-test` (`7fdf6d31`, WIP): 0.14's storage and this one's on one account; how to run it is in its Cargo.toml.

## Tested
- Storage with #1061's mends: 595 passed; 673 with `home-loss-protection`. Each mend's test was red first. Sharing with 0.14: 6 passed at #1062's head (two of them are in the WIP branch).
- #1067: its storage and upload tests, page tests, states test, repository checks. Costs are in its text.
- Before the mends, full Rust suites: #1064 972, #1067 983, #1071 987, #1074 990, #1078 996, #1084 997, #1087 passed, #1090 998; none failed.
- `files-2-wip-up`: page tests, states test and repository checks pass at media, out and grid. Of its Rust, only the tip's `commonty-app-device` was compiled, plus `commonty-app-core`'s `config` test.

**Not tested:** the app's Rust suites (`commonty-app-device`, `-core`, `commonty-app`) on the new heads of #1061, #1062, #1064 and #1067; storage's full suite on #1067; any Rust test on `files-2-wip-up`; the `app-states` Nix check; a phone's file picker; one 100 GB file.

## Next steps
1. Run the app suites at `bf000aeb`, then storage and app suites at `7091bbb7`.
2. After the second look, take #1067 out of draft.
3. Run the suites on each commit of `files-2-wip-up`, push it onto its PR's branch (each is on top of the published head, so no force), take the PR out of draft and its "Draft" lines out of the text. `9680d000` needs the one-line test fix from the tip (`uploads.rs`, `q.put(..., None, 6 << 20)`).
4. Open new PRs for shared and grid, close #854 and #855.

## Commands and traps
- `cargo test --locked --no-fail-fast -p commonty-storage -p commonty-app-device -p commonty-app-core -p commonty-app`. As root, put `setpriv --bounding-set=-dac_override,-dac_read_search` before it. Run `cargo build -p commonty` first, or tests that start the `commonty` program fail. Never `nix flake check`.
- Pages: `tests/web/lists-test.sh`, `node tests/window/states/files.mjs app/web <chromium>`, `.github/tests/test_*.py`. The Mail part of the long-list test fails on a busy machine, on main too.
- After a change to a public item, run `python3 .github/api.py` and commit `api.txt`.
- If #675 lands before #1061: call `earlier_first` (`app/device/src/later_save.rs`) for each path before rename, rename_folder, rename_all, delete_folder, delete_all and restore_all look up what to move or delete. Test: a save waiting for `a`, then delete_all or rename_all to `b`, then `take_inbox`: `a` stays gone, `b` has the text. If #1061 lands first, this falls to #675.
- Known, also on main: `e2e_files::a_file_is_taken_while_a_sync_has_the_client` (Pages, `e2e_files.rs:53`) fails about 5 times in 60; passed to the Pages owner.
- Known: a file 0.14 deletes while the new app, not synced yet, renames its folder comes back in the renamed folder.
- The guide's `docs/guide/apps/files/list.png` and `open.png` show the old screen; left on purpose.

## Second look
What each PR writes and deletes is in its text. Asked for: #1061 (mends), #1067 (points 7, 8, 9), #1074, #1078, #1087 and grid. #1084 also touches storage: each star is a small file.

One private point, told to the coordinator.
