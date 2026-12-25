# Handoff: Commonty Projects

**What it is for.** Projects is planning and tracking for any team (issues, boards, cycles, roadmap, triage), with per-project extras (Gantt, time, money, workload, reports, importers) and links to Git, Pages, Files and Photos plus notifications. Design: `docs/design/projects.md`. The owner's decisions: Linear's feel (calm, dense, keyboard-first, left sidebar); "Issue" everywhere; guests only create issues into triage; hours visible to the whole project, money behind its own grant; phones woken only for assignments and mentions; no store of its own for Projects (core's saves, later the shared records crate); no more mockup drafts, build into the app and let him look there.

**Branches and PRs** (all three PRs are closed, not merged; land in this order, one stack):
1. #357 `projects-design` head `1dd63dcf`, base was `unit-promises` (the app crate split, since merged): design doc, `core/projects`, screens, walk steps, api.txt and contract tests.
2. #368 `projects-extras` head `9717e3b4`, on #357: scheduling and Gantt (with a Lean model in `proofs/model/Projects`), time, money, workload, reports, custom fields, importers, export, their screens.
3. #364 `projects-integrations` head `9dbf55e3`, on #357: links, closing words, notifications, inbox, per-person settings; the person's file refuses to be overwritten when unreadable and says saved only once kept; contract tests for the change log and that file.
Abandoned: `projects-pages` (`8a8d224f`, mapping onto Pages' ladder; the owner decided against a store of its own), `wip-projects-on-350` (superseded by #357).

**Done and tested.** Core tests of `commonty-projects` and `commonty-app-core` pass on each head (#357 143, #368 50, #364 61), clippy clean, `.github/api.py --check` clean, gitleaks clean. Every walk step named `Projects*` and the six-size layout check pass in Chromium against the real core (a scratch harness reading the steps out of `app/tauri/src/walk.rs`, not in the repo). On GitHub the real WebKit walk of #357 passed before the #350 port (board redraw 8 ms against a 100 ms budget).

**Not tested.** The Tauri crate after the #350 port was never built here (no webkit); the Nix `app` check after the port never ran. The three heads are not rebased on today's main (a batch branch holds newer main).

**Unfinished, next step.** Put the team's change log (`Log` trait in `core/projects/src/store.rs`) and the person's file (`PersonalFile` in `notify.rs`) onto core's saves, so nothing is kept by the app itself; rebase the stack on current main (take main's side of the shared lists in `app/core/src/commands.rs`, `app/isolation/index.js`, capabilities, `app/tauri/src/lib.rs` and `walk.rs`, keep Projects' lines; regenerate api.txt); then screens still missing.

**Traps.** Merging with both-sides on list conflicts duplicated a walk step once; check `grep -c '"GameInvited"' app/tauri/src/walk.rs` is 1. The board must stay cheap to redraw (cards are cloned from one template; no `innerHTML`, a test forbids it). `walk_projects.rs` builds the walk's world on the real core. Build and test: `cargo test -p commonty-projects -p commonty-app-core`, `cargo clippy -p commonty-projects --all-targets`, `python3 .github/api.py`; the app check is `nix build .#checks.x86_64-linux.app` (use `path:` for a worktree, `--max-jobs 2 --cores 2` or it runs out of memory).

**Waits for David.** Only a look at the screens in the app; no open decisions.
