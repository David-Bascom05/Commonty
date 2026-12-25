# Handoff: developer docs and the `commonty` command

**For:** 59 pages for developers (`docs/guide/developers`): command line, Git, computers, workflows, buckets, programs' API, building an app. Writing them showed awkward spots in the command; four small PRs mend those.

**Wishes:** docs are one PR, holding only the developer docs (the in-app Docs screen is `main`'s). PR text says what the code does now, not what used to go wrong. Examples use made-up names. No `queue` label and no GitHub runs from a session; the coordinator queues.
Left for later: `git push --force-with-lease`, scp, VS Code. `schedule` and `workflow_dispatch` belong to the Git work (#856).

## PRs, in landing order (all pushed, none merged)

| PR | Branch (`claude/…`) | Head | Base | State |
|---|---|---|---|---|
| #880 unknown options refused, `files delete --dry-run` | `cli-options` | `ae2fb0346` | `main` | ready |
| #893 `--help`, closed pipes, exit 3, `files get --force` | `cli-answers` | `f0cc5b07a` | `cli-options` | ready |
| #883 workflow mistakes in `git runs` and on the Runs page | `workflow-mistakes` | `4afffc051` | `cli-answers` | finished, but set to draft on 25 Dec 18:14 UTC, not by this session; reason unknown |
| #892 cloning a missing repository says so | `no-such-repository` | `8e48b7f9c` | `main` | ready |
| #899 developer docs | `developer-documentation-n70f62` | `882801a5b` | `main` | ready; **last**: it contains the other four |

When a base lands, set the next PR's base to `main`. #756 and #813 (guide layout, Docs screen) are merged.

## Tested, on Linux
- All tests of `commonty-agent`, `commonty-git`, `commonty-git-testing`; clippy; `.github/tests`; gitleaks. Last run with `main` at `bd9e73645`. At `499a8ddc4` only checked: all five merge without conflict.
- Every shell block in the docs runs and is compared with the page, or is listed with why not (`core/git/testing/tests/docs.rs`).
- Site and guide tests, site build; Nix `cargo-nix` and `shipped-features` (before the last merge of `main`); all 136 guide pages drawn in the Docs screen in Chromium.
- #883 and #892 with app-v0.14 on one device folder, both directions: every commit cloned back whole. Not repeated after the last merges of `main`, which left what they store and send alone.

**Not tested:** macOS, Windows, a full app build, the app's window walk, the full Nix `git` check, the computer pages on a real box.

## Unfinished
No code is unfinished. Next: find out why #883 is a draft, then land in the order above. If #883 is dropped, #899 must lose it too, with "When the file has a mistake" in `ci/failures.md`.
When #856 lands, update the docs: `schedule`, `workflow_dispatch`, limited keys for Git.

## Build and test
- `cargo build -p commonty-git -p commonty-git-testing -p commonty-agent --bins`, then `cargo test` with the same `-p`. The docs test needs `aws`, `rclone`, `jq` and Python `boto3` on PATH (versions: `.github/workflows/app.yml`).
- Command reference: `COMMONTY_WRITE_DOCS=1 cargo test -p commonty-agent --test reference`. Public items: `python3 .github/api.py`.
- `for t in .github/tests/test_*.py; do env -u GH_TOKEN -u GITHUB_TOKEN python3 $t; done`
- `node --test workers/site/worker.test.mjs tests/web/guide.test.mjs`

## Traps
- A new command or option needs a row in `app/agent/src/commands.rs` and a line in `app/agent/tests/commands.rs`; print with `say!`, not `println!`. New commands on `main` conflict here.
- A new page must be in `docs/guide/order.json`.
- `test_vm_plan.py` fails when a GitHub token is set.
- `Runs::forget` is `main`'s (a commit's notices); #883's is `Runs::gone` (a repository's mistakes).

## Second look
- `files get` needing `--force` changes what existing scripts must say (#893).
- `git release-download` and `package-download` still replace a local file without `--force`.

One private point, told to the coordinator.
