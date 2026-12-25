# Handoff: testing the app's core

**For:** tests of the desktop app's core (the locked door, full disk, failed saves, sharing) and the in-app Docs.
**The user's wishes:** one finished feature = one small PR to main with its tests, merged when green; no new batch branches. Docs: under the person's menu, a start-here folder, every app a folder, clear enough for someone new. No force pushes, no queue label, GitHub runs only through the coordinator, commits by David Bascom with no attribution lines.

## Open, in any order
| PR | Head | Base | State |
|---|---|---|---|
| #1016 Accounts tests: every signature (replaces #708) | 1e37b6e3e | main | ready |
| #738 Movies: film files that got no entry are deleted by the app | 861d04250 | main | ready, **deletes files**: waits for the coordinator's yes |

Branches: `claude/commonty-testing-core-4zdfqo-accounts-signed` and `-movies-order`.

**Done:** #644, #725 (in batch 7), #737, #756, #813, #905, #975 merged. **Replaced:** #708 (by #1016), #736 (adding half is #975), #532, #557 and the docs PRs #759 to #807 (all carried on). Other `claude/commonty-testing-core-*` branches are old and can be deleted.

## Tested, and not
Both open PRs: their crates' tests, `.github` tests, web tests and gitleaks passed locally with main at b3588956f. No GitHub run. Not run: walk, Nix checks, Windows, Mac, Android, real boxes or devices.

## Unfinished
- **Emptying Photos Trash** (the other half of #736) belongs to the agent with the newer Trash change: entry first, files after, with a note of what is left; keep remaking of missing pictures (remember the ones none could be made for) and restoring while an original is marked. My old code and tests: branch `-photos-order`.
- **Guides for Music and Projects:** write when their screens have landed, one PR each, then check button names (`tests/web/guide.test.mjs`) and take pictures (`app/guide-pictures.sh`). Many task pages still lack a picture, "If something goes wrong" or related links.
- **#738, known gap:** an add paused over a week that resumes just before another device's deletion syncs over can still end as a video without its file; closing it needs a delete only if the note is unchanged.

## Traps
- One private point, told to the coordinator.
- `export CARGO_INCREMENTAL=0 PATH="$PWD/target/debug:$PATH"` (git helper for tests).
- `.github` tests: `env -u GH_TOKEN -u GITHUB_TOKEN python3 -B -m unittest discover -s .github/tests`.
- Web: `node --test tests/web/*.test.mjs app/web/screens/*/*.test.mjs app/web/shared/*/*.test.mjs`.
- Walk and smoke need `xvfb-run -a dbus-run-session`; `WALK_SECTIONS=` narrows it; video steps fail without codecs.
- As root two tests fail that rely on folder permissions (app Photos album, app device part-failed sync).
- GitHub's clippy refuses `fetch_update` without `#[allow(deprecated)]` (Rust 1.85 lacks `try_update`).
- New tests using the app's test device need `#[cfg(unix)]`.
- Full app test builds take over 10 minutes; run per crate. The walk leaves build output in `app/web/guide`: do not commit it.
