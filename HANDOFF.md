# Handoff: the screens of the Projects app

**For:** `app/web/screens/projects`, to be as fast, calm and complete as Linear, in Commonty's own look (tokens, kit, header), with no copied artwork or texts.

**The owner's wishes:**
- Complaints about the app before this work: popups overlap and are too big; no way to put an issue into a project from the issue; the side bar has no visual distinction; Settings opened Commonty's settings, not the app's; far behind Linear in core functions.
- No more mockups for approval: build into the app in small PRs. No filler text, no dead buttons. Desktop and phone, light only.
- Every action shows at once and never waits for a sync. 1,000 issues: open, filter and drag under 100 ms.
- Keep to the kit; new shared parts go into the kit. No new libraries.
- #1052 stays a draft, no CI started: the lander walks it in a group. #1008 and #1026 land first; then merge main in.

## Branches, in landing order (each stacked on the one before)
All start with `claude/commonty-projects-screens-9nod9h`.

| Branch | PR | What it does |
|---|---|---|
| (no suffix) | #1052 draft, base main | side column, tabs over a team's issues, one Projects page |
| `-where-pressed` | #1081 draft, base #1052's branch | one row of tools with Display; kit `pick.js`, `popover.js`; lists open where pressed; Project on an issue |
| `-new-issue` | none yet | New issue: a row of chips, an unmade issue is kept in memory |
| `-issue-page` | none yet | J/K and arrows to the next/previous issue, "…" menu, phone order |
| `-commands` | none yet | Ctrl+K: key hints, finds issues; kit option `hint`, `more()` |
| `-statuses` | none yet | settings: rename and add a status (core `addStatus`, `statusName`) |
| `-groups` | none yet | no headings for empty groups; what leaves a list is no longer picked; project name on one line |

## Tested
- Walk of `-groups` through the real app (projects section) before its last two fixes: **it failed (exit 1)** on one step and one layout fault. `ProjectsTeam` expected a heading for an empty group; its expectation is changed since, not walked again. The layout fault is open, see Next step. Every other step held. Status painted in 35 ms, board after the list in 69 ms.
- `core/projects` tests, `tests/kit/pick.test.mjs` (7), and test_web, test_layers, test_units, test_walk_shards, test_changes, test_guide in `.github/tests`; gitleaks clean.
- #1081 alone: full projects walk, 168 screens, no errors.

**Not tested:** the tip after its last fixes (it builds); each middle branch walked alone; the app crate's own Rust tests (`doortest.rs` lists the new `addStatus`); a real phone, Android, CI, 1,000 issues; Git and video walks (the container lacked what they need).

## Next step
1. Fix the layout fault, cause not looked into: "a popup past its page" for New issue with a kept draft and a list open (step `ProjectsDraft`, from `-new-issue`) at 390x844 and 411x823, and at 480x800 with text 125%; and for Commands with an issue found (`ProjectsCommandsIssue`, from `-commands`) at 390x844 with text 125%. Fix each on the branch it comes from and merge up. Until then these branches are not ready.
2. Build and walk `-groups`. Look at `ProjectsIssue@390x844` (the head should be one row, without branch and Subscribe/Mute) and `ProjectsCommands` (New issue on the same row as the project's name).
3. Open the five missing PRs as drafts, each based on the branch before it.
4. After #1008 and #1026: merge main in. They conflict at the start of `drawProjects`: keep this side. #986 touches the loop in `drawRows`: with both in, a row can only be dragged to a group that has issues.

**Still behind Linear:** inbox in two panes; tabs on the project page; recent items in Ctrl+K; "+" and touch dragging on the board; reordering and removing statuses (removing needs a rule for an issue moved there offline); undated issues in the calendar. Ctrl+K and forms with several fields are still centred popups.

## Other work that touches this
- `claude/projects-column-on-kept-views` (0f55150dd, no commit of this stack changed) is #1052 merged into #1075, which stands on #1008, #1026 and #986, conflicts settled. Its author reports a clean Projects walk of 168 screens. Best base for the rest: merge it into `-where-pressed` and up, in place of step 4. There the list and the board both stay in the page (the hidden one has the class `away`), `drawRows`/`drawBoard` must get the kept answer and never a copy, and a change to rows held in an answer must do `rev++`. `-where-pressed` and later branches do not know these rules yet.
- The UI kit's session planned a kit `picker()`, property button and filter chip of its own. `pick.js` in #1081 does much the same: agree on one before both land.

## Build, test, traps
- `cargo build --manifest-path app/tauri/Cargo.toml` (after a change of CSS only, touch `app/tauri/src/walk.rs`); `cargo test --manifest-path core/projects/Cargo.toml`; `node --test tests/kit/*.test.mjs`; `python3 -B .github/tests/test_web.py`.
- Walk: `WALK_SECTIONS=projects commonty-app --walk` in Xvfb with its own HOME, XDG folders and `dbus-run-session`; 11 minutes; layout faults and the verdict come at the very end.
- Two walks at once push the timing steps over their limits (seen: 52 ms and 105 ms). Run one alone.
- `test_web.py` counts handmade controls, colours and font sizes against `web_had.json`; lower the counts when they fall.
- Kit rule `c-button:not([full]):not(.full)` beats a plain two-class rule: hide a button with `c-button.pj-act…`.
- A class named `.list` picks up Mail's styles.

## Waits for a decision
- Two orders disagree: #1052 stays a draft with no CI, and finished PRs are marked ready (which starts CI). They were left drafts.
