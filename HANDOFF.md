# Handoff: the wall between core and the apps, and its speed

**What it is for.** Core holds whatever can be the only copy of a person's data. An app never does; core never uses an app, and no app uses another. The rules are `docs/design/layers.md`, checked by `.github/layers.py` and `.github/tests/test_layers.py`.

**David's wishes.** The wall protects from bugs, not from hostile apps. It must stay easy to use and to connect things through, and must slow nothing down. Large libraries feel instant: 50,000 photos, 20,000 messages, 10,000 files, 200 repositories. Small finished PRs to main, one feature each.

## Branches and PRs, in landing order

| PR | Branch | Head | Base | State |
|---|---|---|---|---|
| #732 Photos reads a large library in steps; `Client::list_under` lists one folder | `claude/large-libraries` | `ece3d233c` | main | ready |
| #828 the list of files copies less; folder entries left out | `claude/list-no-copies` | `7e7703422` | #732's branch | ready |
| #824 Git looks only at one repository's files | `claude/git-one-folder` | `b80e8f797` | #732's branch | ready |

#828 and #824 do not depend on each other. After #732 lands, their base becomes main. If #732 is squashed, move each one's own commit onto main: `5022ee2a4` for #828, `46964ad47` for #824.

Finished: #631, #694, #690, #717 (all through batch 7), #733 (through #930). #741, #742 and #842 (Mail and Photos lists) went into #676, which #1040 replaced (`claude/core-saves-mail`, another session's). #732's commit was `cf4d1b081` before it moved to main (now `919107e15`); the Files branches (#770, #819 and those above) still carry the old one.

## Tested

The full suites ran on the heads before the last merge of main (`919107e15`, `5022ee2a4`, `46964ad47`):

- #732: storage, storage-net, Photos store, Photos, Movies, Games: 985 passed, 1 failed (first item under Traps).
- #828: storage, storage-net, device, Photos, Mail: 1,074 passed, 3 failed (both items under Traps).
- #824: all Git crates: 234 passed, 0 failed.
- Then main at `499a8ddc` was merged in. Its one conflict was two new tests side by side in Photos' `library/tests.rs`; both stay. On the new heads only these ran, all green: the Photos store (#732), storage's unit tests (#828), Git's test `many` (#824), and for all three the layer rules, `api.py --check` and gitleaks.
- Not run: VM tests, Nix builds, the app's real window, a phone.

## Unfinished

Nothing is half-built. Next step: land the three. Ideas not started: the cause of the failing device test below.

## Traps

- Two tests make a folder unwritable and fail as root; both pass as an ordinary user: `a_photo_from_before_chunk_keys_goes_into_an_album` and `a_sync_that_failed_part_way_is_not_whole`.
- `a_sittings_keep_records_wait_for_no_pass_before_it` (device) fails about 9 of 10 times when run alone, on main at `6645941c5` too ("no sync was whole"). Cause not looked for.
- #765 (folders, another session): it meets #828 in `client.rs`, at `list_without`/`named`. Keep #828's side, which already leaves folder entries out.
- #764 (names, another session): Photos' and Movies' own lists become `c.list_under(prefix).into_iter().filter(|l| commonty_app_core::apps::own_file(&l.name))`.
- #1040 may meet #732 as #676 did, in Photos' `photos.rs`, `library.rs` and `library/tests.rs`. What worked: #676's side, `c.list_under(prefix)` in `photos.rs`, both sets of tests, `Clone` on the test's `Name`.
- An app may keep no `static`, not even a counter in a test: `test_layers.py` refuses it.
- With one cargo target folder shared by several checkouts, cargo may reuse another checkout's build. Touch the sources first.

## Commands

- `cargo test --offline -p commonty-storage -p commonty-storage-net -p commonty-photos-store -p commonty-app-photos`
- Git: first `cargo build -p commonty-git -p commonty-git-testing --bins`, with the target's `debug` folder in `PATH`; then test `commonty-git`, `commonty-app-git` and `commonty-git-{box,core,monty,testing,view}`.
- `python3 -B .github/tests/test_layers.py`; `python3 -W ignore -B .github/api.py --check` (without `--check` it rewrites each `api.txt`).
- Long lists: `bash tests/web/lists-test.sh <tests/web> <app/web> <chromium> <tests/photos/serve.py>`, full paths, from an empty folder.

## Waits for somebody

- A second look at #732, #828 and #824: Photos and Git treat a file missing from a listing as gone, so a wrong listing could lose data. No keys, box or live service is touched.
- David: may other apps show a page's text? Only Pages' own crate can read it; a plain-text export in core would solve it.
