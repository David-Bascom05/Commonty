# Handoff: Commonty's browser extension

**For:** our own extension that fills passwords from the running app. Goal: match 1Password's extension.

**David's wishes and decisions**
- Passwords only, nothing for other apps. Small PRs, built rather than drawn; he looks once it is in the app.
- Ask once per browser, not after every unlock. The switch stays off by default. Menu within 100 ms.
- In the app: the browsers allowed with last use and Remove, and a quiet line when one fills or saves. The same browser started differently asks again, if that can be told.
- Passwords go only through the app's one door for programs. No code or text from other extensions, no new library without asking.
- No store account, terms or money: the store ($5, Google's terms) is David's to decide.

**Branches**, each on the one before; land in this order. All PRs are drafts, no checks have run on GitHub. `B` = `claude/commonty-browser-extension`

| PR | Head (commit) | Base | State |
| --- | --- | --- | --- |
| #1079 fill a login | `B-v4va33` (5851cdf9) | `main` | draft, changes asked |
| #1083 save a login | `B-2-save-v4va33` (d541b4ff) | #1079 | draft, changes asked |
| #1085 one-time codes | `B-3-codes-v4va33` (5526fd9a) | #1083 | draft, follows the two above |
| #1086 strong passwords | `B-4-generate-v4va33` (0ee976e9) | #1085 | draft |
| none | `B-5-browsers-v4va33` (7d3cfe95) | #1086 | WIP |

`main` was 42 commits ahead of the stack and is not merged in.

**Done and tested** (#1079 to #1086): `tests/extension/fill.mjs` 20 of 20 in Chromium 159 on Linux against a stand-in app behind the real door; the field finder right on our 48 forms; Rust tests of `commonty-agent` and `commonty-passwords`; the Lean model; press to menu about 80 ms, at most 94.
**Not tried:** the running app with a real login; Chrome, Edge, Brave, Mac. Windows and Firefox are not built.

**WIP branch:** written: a browser's start (switches, some environment) is part of its identity on Linux; last use kept in `app/tauri/src/browsers.rs`; the list, Remove and what was filled in Passwords settings; the toast; the reason shown in the question. It compiles; the agent crate's tests and the app's `browsers` and `agent` tests pass. Not done: the screens never looked at, `fill.mjs` and the repository checks not run, no browser test for a different start, docs not updated.

**Next step: the second look's five changes. None is started in code.** Each needs a test that fails first, in the PR it belongs to, then merged up the stack.
1. `fits` and `known`: limit different sites a minute, and 30 different logins filled an hour; past it the app's window asks. Measure 50 tabs restored at once; they must never hit it. Idea: `core/passwords/src/api.rs` counts and refuses with a marker, `passwords()` in `app/tauri/src/agent.rs` asks through `confirm` (a new `Risk`) and repeats the request. The level "Allow everything" skips `confirm`: this must not.
2. `known`, for a login that asks for the PIN: never compare the password, answer only that one is there. `keep` refuses a double by calling `known`, so it needs the same.
3. A script the browser starts can `exec` our command and passes the parent check. I found no simple way to tell. So say it in the table and docs, and rename the test `only_the_browser_itself`.
4. A login saved with http, on an http page: a second press like `near`, except for addresses in the house (`fit.rs`).
5. PIN logins stay listed and marked; a press brings Commonty's PIN question, then fills that one. `devkey::confirm`, as in `turn_on`, checks a PIN. If over a day: "Open in Commonty". Trap: the popup closes when the app's window comes up, and `worker.js` then posts to a closed port.

**After that:** history of made passwords (until then one is lost if the save question is dismissed), search in the popup, passkeys, cards and addresses; then `docs/design/extension-parity.md`.

**Traps**
- The app knows the browser, not which extension runs in it: our id comes from a public key. Tried: another extension with our id is answered.
- Packaged browsers add their own switches, so a first question must not call that unusual.
- In `fill.mjs`, never compare a Playwright frame in an assert (memory runs out); `evaluate` counts as a person's press.
- gitleaks: the extension's public key is allowed by its exact value.

**Commands**
```
cargo build -p commonty-agent --bin commonty-cli
cargo build -p commonty-app-passwords --example passwords_stand_in
node tests/extension/fill.mjs [--shots <folder>] [--only <words>]
node tests/extension/browser.mjs
cargo test --locked -p commonty-agent -p commonty-passwords
python3 .github/api.py     # after changing a public Rust item; then .github/tests/test_*.py
```
New door requests also go into `proofs/model/Agent/Edge.lean`.

**Waiting:** David: the store account, when it is worth installing. Second look: again at the door once the five changes are in.
