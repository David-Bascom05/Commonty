# Handoff: Projects (issues, boards, cycles, projects)

**What for.** Projects is the app's issue tracker (`core/projects`, `app/projects`, `app/web/screens/projects`, design in `docs/design/projects.md`). The owner tried it and found it far behind Linear: too many core functions missing, popups too big for what is in them. Wishes: complete features in small PRs to main, no drafts or mock pages (they look at it in the app), every action instant and never waiting for a sync, no page without a way back, the kit's parts only, no filler text or extra settings.

## Branches and PRs, in the order they land

| # | Branch | Head | Base | State |
|---|---|---|---|---|
| #1008 | `projects-states` | 7fd5eaaa7 | main | draft, another session's |
| #1026 | `projects-more-states` | 06da865a5 | `projects-states` | draft, another session's |
| #986 rows dragged in a list | `claude/projects-drag-rows` | d2a60d1a3 | main | ready |
| #1075 list and board kept in the page | `claude/projects-board-switch` | 890a0903e | `projects-more-states` | ready; contains #1026 and #986 |
| #1052 short side column, tabs | `claude/commonty-projects-screens-9nod9h` | c3e6072e4 | main | draft, another session's |
| no PR | `claude/projects-column-on-kept-views` | 0f55150dd | – | #1052 merged into #1075, clashes resolved |

#986 clashes with #1026 by itself; #1075 has the two resolved. In main already: #887, #894 to #897, #934 to #937, #958, #959, #977. Every other `claude/projects-*` branch is replaced by those.

## Done and tested
On 0f55150dd: the walk's Projects section (168 screens, no errors), `tests/window/states/projects.mjs` (240 pages, no faults), door test, core and app unit tests, clippy, repository checks, gitleaks. Board after list, 2,000 issues, CPU slowed 4x in Chromium: 756 ms on main, 49 on #1075, 35 with the column (slowest 82; measured just before the last small change). **Not tested:** Nix checks, Windows, Android, a real phone; the walk on 890a0903e by itself (it ran on 501c998f6, before the merge of #1026's last commits).

## Unfinished
No code is half done. Next step: fast-forward #1052's branch to 0f55150dd (its commit is an ancestor), then land in the order above.
Still missing next to Linear, not started: "go to" keys for projects, cycles, backlog and views; images and files in an issue; a list of names at @ in a comment; replies and reactions; documents written inside a project.

## Traps
- List and board of one place both stay in the page; the hidden one has the class `away`. Look for `.pj-list:not(.away)`. `draw()` swaps only what is around them, so no listeners on `.pj-listwrap` or `.pj-main`.
- A kept view is found by the identity of its answer: never give `drawRows` or `drawBoard` a copy. Whatever changes rows in an answer must do `rev++`.
- WebKitGTK styles every row again when a list is put back into the page, and also for `inert`, `content-visibility: hidden` and inherited properties on it (35 to 70 ms). Chromium does not show this: measure in WebKitGTK (its MiniBrowser under Xvfb will do).
- Timed walk steps use `__w.work`, the page thread's CPU time, read by a synchronous request. The wall clock and asynchronous readings both failed on a busy machine.
- All module state must be emptied in `forgetSession` (a lock; `tests/web/app.test.mjs`).
- Files the app writes under `projects/` are known by exact shape only (`own_file` in `app/core/src/apps.rs`); the rest there is the person's.
- `a_sync_that_failed_part_way_is_not_whole` fails when run as root, and only then.

## Commands
- Core: `cargo test -p commonty-projects`. Pages: `node --test tests/web/*.mjs`; `node tests/window/states/projects.mjs app/web <chromium>`.
- Repository checks: `python3 -m unittest discover -s .github/tests`.
- Walk: `cargo build -p commonty-app`, then under Xvfb and dbus-run-session, with HOME and the XDG folders in an empty place, `WALK_SECTIONS=projects commonty-app --walk` (about 8 minutes, alone on the machine if timed). `WALK_UNTIL=<step>` stops early.

## Waits for a decision by the owner
1. The same field changed on two devices offline: today the device with more changes since the last sync wins; should the later edit by clock win? (One place in the code.)
2. Sharing a team between people: a service of its own (recommended) or inside Files. No code yet.
3. Ctrl+B: switch list and board as Linear does (recommended), or go on copying the branch name.
4. Where images and files of an issue are stored.

**Second look:** nothing open here touches keys, a box or a live service, or changes what is saved.
One private point, told to the coordinator.
