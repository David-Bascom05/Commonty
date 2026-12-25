# Handoff: Git hosting and the Git pages (2026-12-25)

**Aim.** Commonty Git and CI good enough to host a project like this one, and Git pages with what GitHub's have.
**Owner's wishes.** Do not move, copy or mirror this repository to Commonty Git yet. One limited-key system only. One finished feature = one small PR to main with its tests; tests are the gate; say when a PR can lose data, touches keys, or changes a box or live service (second look). Ask first before anything that could lose data, a new library, font or model, money or an outside account, a deploy, a new top-level folder. No attribution or session lines. GitHub runs and merging belong to the coordinator.

## PRs, in landing order
| PR | Branch @ head ← base | State |
|---|---|---|
| #834 | git-related @ 492968d0a ← git-front | ready. Top of one group: holds #772, #793, #826, #809, #829, #830, #833 and #914's first commit; merged cleanly with main 499a8ddc4. Land this head; lower heads conflict with main on their own. Second look: #772 (keys), #829 (can make public), #830 (branch protection) |
| #914 | git-history-count @ 7646dd036 ← main | ready (a main merge was added by someone else). #900 overlaps: keep #914's counting |
| #1073 | git-wait-closes @ f55cdc424 ← main | ready |
| #994 → #995 | git-concurrency-groups @ 3f41007ef → git-deploy-environments @ 7cbffb384 | ready; second look asked for and its points mended |
| #892 | claude/no-such-repository @ 8e48b7f9c ← main | ready; tested only at f20245c27 |
| #938 → #953 | git-github-needs @ e5ffe298b ← main; git-start-by-hand @ 0e268003f ← #938's | clean with main; tested before main moved (on #953) |
| #474 | git-host-rest @ 03def99d2 ← main | draft: conflicts in commonty-cli.rs and docs/design/git.md. Second look: uses a GitHub token and pushes |
| #883 | claude/workflow-mistakes @ 4afffc051 ← claude/cli-answers | draft: its Rust tests never ran |
| #824 | claude/git-one-folder @ 46964ad47 ← claude/large-libraries | conflicts with main; check whether its base still lands |
| #856 | git-box-release @ 21131a214 | draft, to be split and replaced: schedules and job tokens (design: docs/design/git.md on git-env-design) |

Merged: #458, #709, #722, #981. Closed as replaced: #464, #716, #718, #723, #724, #730, #731, #734, #735, #739, #919, #928.
WIP, no PR: git-walk-draws (the walk's DrawsFromDeviceGit step takes the best of three cold openings, limit 300 ms unchanged).

## Tested and not
Chain: 672 Rust tests on c9e504142, .github tests, git-site, git-ui, ui-crawl, long-lists, gitleaks; the Git section of the window walk passed on 492968d0a. #994 659, #995 661, #1073 655 Rust tests. The one failure everywhere is a_sync_that_failed_part_way_is_not_whole, which needs a non-root user. No window walk for #994, #995, #1073; no job ran on a real box; 0.14 compatibility was tried for environments (before the last main merge).

## Next steps
1. git-walk-draws: the walk was stopped while building. Run it, read the three "drawn in" times; if near 300 ms, make the page faster. Then PR.
2. Big repository slow to first show (request from a user). Timed, 131 files of 2 MiB, local folders as boxes: push 22.8 s; first list on the pushing device 2.4 s and first page on a new device 2.3 s (2.2 s of it indexing); later looks about 0 ms. A new device downloads every pack before showing anything (fill_timed, core/git/remote/src/app.rs). Idea, untried: push commits and trees in a pack apart from file contents, fetch it first.
3. #856: #961 is merged, so its controller parts can start. Control goes out before the app for schedules; boxes need the new image before job tokens.
4. Not built: archive, transfer, merge ways, delete branch after merge, features on/off, people and roles, Download, commit → PR link, Insights, webhooks. The list with GitHub is in #938.

## Waits for a decision
Git's icon (three drawn, C recommended). The look of the settings pages (mock: git-settings-mock, docs/mock/git-settings.html). OIDC tokens stay held.

## Build, test, traps
`cargo test -p <touched crates>`; `python3 -m pytest .github/tests`; `nix build .#checks.x86_64-linux.<git-site|git-ui|ui-crawl|long-lists>.entries.<name>` as each exists; `gitleaks git --config .gitleaks.toml`. Walk: `nix build -L .#checks.x86_64-linux.app.entries.walk` (about 35 min); for Git only, temporarily export WALK_SECTIONS=git in app/package.nix.
Traps: `cargo test -p` with a crate the branch lacks runs nothing at all, so check the passed count. Tests using commonty_app_device::testing need #[cfg(unix)]. A branch holding 87105074c is never merged or pushed. Don't share a target folder between old and new trees. A "did not hold" line in a walk log belongs to the next step listed.
