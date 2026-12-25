# Handoff: saves in order, picking files on a phone, a computer that carries on

## What it is for
Hunting faults where a person's data is lost, refused or held up, and mending them in small PRs.
David's wishes:
- The defence is against mistakes of our own apps, not against hostile ones.
- Nothing a person does waits for a sync or is refused because of one. Copy is minimal, and there are no new libraries.
- One finished feature is one small PR to main, with its tests.
- Commits are by David Bascom, with no attribution lines. Run gitleaks before each push. GitHub runs and the queue label are the coordinator's.
- PR texts say only what the code does now.

## Branches, in landing order
| PR | Branch, head | Base | State |
|---|---|---|---|
| #657 | `claude/compute-box-carries-on` 3519f4373 | main | Ready. Changes the compute box: second look |
| #675 | `claude/newer-save-stays-2` 9cf3cdce4 | #1040 (`claude/core-saves-mail`) | Done, lands after #1040. The PR itself is a draft and still shows the older head 52253f4ee (branch without `-2`), which is replaced. Touches saves: the lander read the same change and said yes |
| none | `claude/newer-save-folders` ce9eaac2d | a trial merge of the above and #1061 | WIP. Only its top commit is for keeping |
| none | `claude/phone-pick-limit` 1351eb742 | main (b3588956f) | WIP |
| #643 | `claude/download-everything` 6c30bf5bc | batch-fixes-6 | Open, **not in main**: `app/device/src/download.rs` is not there. Needs to go onto main |

Replaced or handed over: the Files screen is with another session (#1060 to #1090). `claude/files-leftover` is an older copy of it, for comparison only. #677 (`claude/careless-client-tests`) is closed, its tests came in with batch 7.

## Done and tested
- **#657**: unit tests, and `tests/compute/carries-on.py` with a real Debian guest on QEMU, all four cases. Not run: `compute-boot`, the agent's install on Fedora.
- **#675 on #1040**: the tests of commonty-storage, -app-device, -app-passwords and -app-mail pass, except `a_sync_that_failed_part_way_is_not_whole`, which cannot pass as root.
- **newer-save-folders**: `rename`, `rename_folder`, `rename_all`, `delete_folder`, `delete_all` and `restore_all` take in what waits for their paths first. Three tests in `earlier_first.rs` failed before and pass now; `drive.rs`'s tests pass. The rest of storage's tests were not run on it.
- **phone-pick-limit**: the phone's picker takes no size at all any more. A picked file (`app/device/src/picked.rs`) is opened when it is read. Photos, Mail and Pages use it on phone and desktop. Its new tests pass (3 in app-device, `picked_` in app-photos); it builds for Android with clippy's warnings as errors, and the Kotlin compiles.

## Next steps
1. phone-pick-limit: run the tests of commonty-app-core, -device, -photos, -mail, -pages and commonty-app, and clippy with `--all-targets` on Linux (neither was run; Mail's end-to-end test was edited and not compiled). Try it on a phone or the emulator: a cloud file, a large film. Then take "WIP:" off and open the PR.
2. When #1040 is in: point #675 at `claude/newer-save-stays-2`, or open a new PR for it.
3. Whichever of #675 and #1061 lands second takes the top commit of newer-save-folders.
4. #643: onto main, run its tests again.
5. Reading the phone-only code of Photos and Files: read once, nothing changed beyond the picker.

## Traps
- Tests of the device need the command built first: `cargo build -p commonty`, then `COMMONTY_CLI=target/debug/commonty cargo test …`.
- `api.txt` files are made by `python3 -B .github/api.py`; `.github/tests/test_*.py` are quick and catch the most.
- Phone code is not compiled by a desktop build. The `android` job in `.github/workflows/app.yml` has the commands; an NDK and `rustup target add aarch64-linux-android` are enough.
- `carries-on.py` needs root, QEMU and Debian's cloud image. It is slow without KVM.
- Do not switch a worktree to another commit while its tests run.

## Waiting for a decision or a second look
- #657: second look (it changes the box).
- #643: whether it lands as it is or is cut smaller.
- Some private points, told to the coordinator.
