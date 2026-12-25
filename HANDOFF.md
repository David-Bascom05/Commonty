# Handoff: Pages

**What for.** Pages is to do all that Notion does, built from the kit's parts, plain JavaScript, no new library without David's yes.

**The user's wishes and decisions**
- Every "/" command Notion has; `/table` is a plain table, `/database` a full one in the page. Pages and databases are one kind of thing. `/page` makes a subpage.
- Ctrl+B and the other shortcuts, a bar over chosen words; one Export entry that opens a choice; Private, History, Comments, Duplicate, Delete, Export in one corner menu.
- `/photo`, `/file`, `/pdf` also take files from the computer. "Type / for commands" only on the line with the cursor. History fits its window and is easy to read. Few interrupting windows, things open where you press.
- `> ` makes a quote, toggle comes from "/". The trash does not empty itself. Pictures from the device are the page's own files. Fixed named colours. Custom emoji: one account record every app reads.
- No mock-ups or drafts for approval: small finished PRs, he looks in the app. Ask first about data loss, a library, money, deploying, a new top-level folder.

**Ready PRs, in landing order.** Each has its own tests; the walk of Pages ran green on or just before each head.

| PR | Branch, head | Base | What |
|---|---|---|---|
| #861 | pages-undo `133dc5c79` | main | undo and redo; was given to the lander |
| #874 | pages-mends `ebd144246` | pages-undo | shortcuts, bar, export, Enter after a checkbox. Second look: how typed letters are saved |
| #904 | pages-table `1a9d64a17` | pages-mends | `/table` |
| #910 | pages-commands `ab18811ee` | pages-table | callout, contents, date, page link |
| #915 | pages-toggles `acf42c1ce` | pages-commands | toggles, lines inside lines |
| #916 | pages-one-kind `f0b2caa8c` | pages-toggles | databases in pages, rows as pages. Second look: new kind of page |
| #927 | pages-emoji `dea8bd1e3` | pages-one-kind | shared emoji picker |
| #942 | pages-slash `413b2083c` | pages-emoji | line handle, "/" anywhere |
| #1031 | custom-emoji `5ba29440f` | pages-slash | custom emoji. Second look: new account record |

On main, in any order: **#1066** page-file-gap `bdb054b51` (a file just added is readable at once; lands before #1042, which is rebuilt on it; second look: when a waiting copy is deleted), **#1017** pages-narrow `668560589` (phone), **#1021** pages-wide `fdcb04878` (wide tables). #1017 and #1021 clash with the stack: whichever lands later needs a rebase. They replace draft #571, which can be closed.

**WIP, pushed, no PRs.** Each is one commit on the one before; the first stands on custom-emoji.

| Branch, head | What | Checked |
|---|---|---|
| pages-media `d47e24b14` | photos, films, sounds, PDFs from the device, seen or played in the page | 15 browser checks, file tests of the core |
| pages-quiet `1919534b4` | hint only at the cursor, `**bold**` as typed, delete without a question but with Undo, import and pickers in place | 13 browser checks |
| pages-fields `804e6a22e` | columns, options, rows made where pressed; formulas written with names; new columns in order | 21 browser checks |
| pages-history `51d798b51` | history by day, page with its looks, changes marked | 4 browser checks |
| pages-wip-checks `f6b4b5b59` | those browser checks, not meant to land as they are | after their paths were changed, not run again |

The app builds at pages-history and all `app/web/screens/pages/*.test.mjs` pass there. **Not run on these four:** the desktop walk (its steps are changed or added in each), the whole core tests, clippy, core's page audit, the door test, Android, a real phone, playing films in the desktop window.

**Where I stopped.** Next step: run those on each of the four, look at the history window with several versions in it (only one was checked), document it in `docs/design/pages.md`, drop "WIP:" and open the PRs. Rebasing onto main clashes in `pages.css` at `.hwrap`: the new history rules replace main's.

**Still to build.** Columns side by side (idea: a `col` property on lines, so older versions show them one under another), toggle headings, button, synced block, tabs, `/board`, `/calendar` and the other views as commands, a table's view remembered, colours and actions in "/", custom emoji as page icon and in Projects and Mail, family and organisation emoji. Mentioning people and reminders wait for shared pages.

**The user's points.** On main: `/page`, corner menu, history fits. In ready PRs: Enter after a checkbox, the tick, shortcuts, bar, export, emoji, `/table`, one kind of page. In WIP: files from the computer, the hint, readable history, fewer windows. Missing: the commands under "Still to build".

**Commands and traps**
- App: `bash .github/app-build.sh`. Tests: `cargo test --profile test --offline -p commonty-app-pages -p commonty-pages-engine`, `-p commonty-app-core` (page audit), `-p commonty-app --lib` (door test); clippy with `--all-targets --no-deps -- -D warnings`; `.github/tests/test_web.py`. Walk: `WALK_SECTIONS=pages commonty-app --walk` under `xvfb-run` and `dbus-run-session`, with a HOME of its own.
- Browser checks: copy `tests/window/pages/window_bridge.rs` to `app/pages/examples/`, build it with `cargo build --profile test -p commonty-app-pages --example window_bridge`, then `node tests/window/pages/media.mjs`.
- App code: no `setAttribute`; one `function take(`; no `:is(a, b)` in CSS; every new `do:` goes into the list in `doortest.rs`. New block properties go into the lists in `pages.rs` and `pages_copy.rs`.
- One cargo job per target folder; two walks at once make its speed limits fail. The device tests need `ssh-keygen`.
- An older app must open whatever a new one writes: prefer a property on a known kind to a new kind.

**Waits for David.** Equations and diagrams (a library); bookmarks and embeds (they contact outside sites). Private points were told to the coordinator.
