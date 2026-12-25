# Handoff: the shared space between apps

**For:** apps share viewers and parts without depending on one another. The shape: apps → `app/web/shared/<name>/` → `app/web/shared/kit/`, never back; a shared part knows no app. The user's wish: nothing breaks or slows down because of it. The kit moves into the shared space too.

## Branches and PRs, in landing order

| PR | Branch | Head | Base | State |
|---|---|---|---|---|
| #779 | `claude/shared-space-between-apps-g3fe8v` | `2fc5edf5a` | `main` (rebased on `6c1e67d3d`) | draft; finished, needs a rebase |
| #843 | `claude/shared-video-on-first-use` | `13cbceb35` | #779's branch | draft; finished, follows #779 |

- **#779**, six commits: video and photo parts moved; the kit moved; the layer check; lock card, QR code and key moved; the `between` walk; an example.
- **#843**, two commits: mp4box.js loads with the first video; Git's screens load once Home has drawn. The second can be left out alone.

Nothing is unpushed. No GitHub runs were started on the present branches.

## Tested on these heads

- Layer check, script tests (183 and 184), 130 page tests in Node, gitleaks: pass on both. The Photos and errors pages in Chromium: checked on #779.
- Window walk of Photos, Movies, Pages, `between`, 205 screens. #779: no errors. #843: two steps over their limit, `MoviesSeek` 109 ms of 100 and `VideoHevc` 346 ms of 300, with two windows running at once; cause not found. In 4 alternating runs per branch neither went over:

| Median ms | film seek | HEVC start | video start | video seek |
|---|---|---|---|---|
| #779 | 71.5 | 141 | 68.5 | 74.5 |
| #843 | 66 | 153 | 67.5 | 62.5 |

- The whole window walk and the agent test passed only on an earlier base (`f47974fb7`).
- #843's gain, measured before the rebases: start to login 142 → 114.5 ms, memory 100.1 → 95.1 MB.
- **Not run:** Nix builds, VM tests, Windows, macOS, Android.

## Next step

The coordinator held #779 to land last among changes to `app/web/kit`, in a window with other kit changes stopped. That window never opened. When it does:

1. Rebase #779's six commits on `main`, then #843's two on it. The rebase needs `--force-with-lease`.
2. Conflicts today (`499a8ddc4`): `.github/units.py`; `.github/tests/{test_checks_run.py,test_units.py,web_had.json}`; `app/web/app.js`; `screens/files/files.js`; `screens/pages/pages.js`; `screens/passwords/settings.js`; `screens/projects/{calendar,links,projects,settings}.js`. `kit/icons/star.svg` goes to `shared/kit/icons/`.
3. Find old paths in files `main` added, which git doesn't flag: `git grep -nE '"(\.\./)+kit/|\./video\.js|app/web/kit|web/kit/'`. Look in `core/`, `tests/`, `app/site`, `app/git-site.nix` and docs as well.
4. Run the tests below, update both PR texts, then mark ready.

## Commands

- `python3 -B .github/tests/test_layers.py`, then `env -u GH_TOKEN -u GITHUB_TOKEN python3 -B -m unittest discover -s .github/tests -p 'test_*.py'`. With a token set, `test_vm_plan` fails.
- `node --test tests/web/*.test.mjs`. How the Chromium tests are called: `tests/default.nix`.
- `bash .github/app-build.sh`, then in `app/`: `WALK_SECTIONS=photos,movies,between,pages ./check-native-ui.sh <binary> <log folder>`. Without `WALK_SECTIONS` it walks everything.

## Traps

- `web_had.json`: a count moves with its file and is never raised. A dropped error, `.catch(() => {})`, needs its reason in a comment on the line.
- `tests/web/lists-test.sh` uses a fixed port: never two at once. It failed in Mail on `main` too; #969 has since been merged to mend that, and it was not run again here.
- `ProjectsStatusPainted` (50 ms) missed now and then, with and without this work. No limit was loosened.
- #826 and the Git PRs edit `git/inapp.js` as #843 does: what they add to `own` belongs in `ready()`.

## Waiting for a decision

- When #779 lands. Best with all of `app/web` held, not only the kit: every new import of the kit is an old path.
- Whether to split #779: beside the moves it is +796 −335, over the 500-line rule. The `between` walk and the example could be a PR of their own.
