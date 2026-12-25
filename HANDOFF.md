# Handoff: the UI kit (`app/web/kit`)

**For:** one set of parts, colours and font sizes for every app's screens. Rules: `docs/design/app.md`, "Errors" and "One look".

**Wishes and decisions**
- No new look; behaviour stays. Nothing slower: over 3 % or 5 ms at the start is to be mended.
- Every error can be copied, never with names, addresses, file names, keys or what was typed.
- An unanswered call is one plain line, "No connection", with Try again; never because a sync is under way.
- Small PRs on `main`, each with its own tests and one real use. No drafts to approve: David looks once it is in the app, Projects included.
- Order given: picker, property button, filter chip, then Git's labels and reviewers on the picker, then Git's other screens.
- The picker opens at the pressed thing without covering it, stays inside a 900x600 window, works by keyboard, draws 1,000 entries without a delay.

**Branches, in landing order** (none conflicted with `main` on 2026-12-25)

| PR | Branch | Head | Base | State |
|---|---|---|---|---|
| #1065 | `claude/no-connection` | 99a81bfc | main | ready |
| #1091 | `claude/kit-picker` | 5c4bf7da | main | ready |
| none | `claude/kit-property` | 3625b4f4 | on #1091 | WIP |

#1065 and #1091 do not need each other. Merged: #769, #929, #930, #931. Replaced by those three: #773 to #832 of the kit, and their `claude/*-kit`, `claude/kit-*`, `claude/copy-errors`, `claude/error-words`, `claude/git-select` branches. #841 was closed (see its comment); `claude/games-kit-841` is an unused merge of it.

**Tested**
- #1065: Rust tests of the crates touched, kit tests in node, `app-errors` and other page checks in Nix, the walk of Mail, Settings, Computers, Git and Games. Not compiled: the updater's Android half. Start time not measured again.
- #1091: new check `kit-picker` (Chromium, 900x600 and 500x900; seen red when the list covers its button), Projects' walk (158 screens, no errors). In WebKitGTK 1,000 entries open in 12 to 19 ms. Not tried: a real phone, a real screen reader.
- `claude/kit-property`: `kit-picker` with its new part passes, the repository's script tests pass, the issue page looked at in Chromium. Not built into the app, not walked.

**Where it stopped, next steps**
1. `claude/kit-property`: build, walk `projects`, drop "WIP:", open the PR on #1091's branch (on `main` once that is in). It adds `kit/property.js` (`c-property`), used on Projects' issue and project pages.
2. Filter chip, not started: field, is / is not, values, x. Its first place is `filterChips()` in `screens/projects/projects.js`; `filterMenu()` and `filterValues()` there move to the picker. `c-chips` is another thing and stays.
3. Git's labels and reviewers, then its other screens. Later: colour picker, one copy button for ordinary text, Projects' other lists still on its own `picker()` popup.

**Traps**
- A floating layer closes when the window loses the focus. The walk resizes the window between steps and that can take the focus: open and use a list in one step (`__w.chain`).
- A page drawn anew under an open list needs `find` (see `pick()` in `projects.js`), or the list closes.
- Screens' styles are global: a kit part needs class names of its own (`.list` leaked into the picker).
- "No connection" is told by an unseen mark at the end of the error's words (`core/accounts/client/src/away.rs`); `failure.js` alone reads it. A typed error would change about 35 commands.
- As root, `a_sync_that_failed_part_way_is_not_whole` fails (it needs a folder that refuses writing); it passes as an ordinary user.
- The device and Git end-to-end tests need `commonty`, `commonty-git` and `commonty-git-testing` built first, and `target/debug` on `PATH`.
- PR #1052 changes `projects.js` too.

**Commands**
- `nix build .#checks.x86_64-linux.kit-picker` (also `app-errors`, `long-lists`, `icon-lines`)
- `node --test tests/kit/*.test.mjs`; `python3 .github/tests/test_web.py` (counts in `web_had.json` only fall); after a new `pub` item `python3 .github/api.py`
- `nix develop .#commonty-app -c cargo build --profile test -p commonty-app --bin commonty-app`, then `WALK_SECTIONS=projects commonty-app --walk` under Xvfb

**Waits for David:** may the app keep a small log file on the device, without names or secrets, so that copied errors can hold its last lines? Nothing is built.

**Second look:** Games' upload and move were not in `main`'s `games.rs` when last looked at; #820, #825 and #835 are said to carry them.
