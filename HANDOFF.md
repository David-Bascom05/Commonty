# Handoff: Passwords (Bitwarden-compatible vault, in the app)

**Purpose.** Passwords is an app on Home on every device. First open sets it up in place (PIN, no trip to Settings). Its settings live inside the app. The user wants: a sidebar (All, Logins, Passkeys, Cards, Notes, Identities, folders, Trash; Shared links only where the link page exists), a list with search on top, a detail pane with large copy buttons, edit in place, a generator beside the password, a useful empty first screen, nothing blank, built from kit parts, no mock pages for approval (small PRs that merge when CI is green). What is typed and not saved must survive a lock, sealed like the entries.

**Branches / PRs (all pushed, authored David Bascom; land in this order)**
1. #1036 `passwords-screen-2` head d540907a0, base main: new screen (replaces #917). Ready.
2. #1037 `passwords-edit-3` head 8a6e8adf8, base `passwords-screen-2`: edit in place + generator panel, walk and guide fixes (replaces #812). Ready.
3. #1088 `passwords-draft-3` head 2fbb462ec, base main: draft sealed as one value, loss mends (replaces #971). Ready; its walk steps are on the OLD screen, so after 1036/1037 land, its walk.rs steps (Draft*, Reopen*, PickAgain) need porting to the new selectors (`c-listitem`, `.pw-top`, `c-sidenav`, `#pw-list c-empty`).
4. #1070 `loopback-v4-mapped` head 847b921a0, base main: owner check also reads /proc/net/tcp6 (::ffff:127.0.0.1). Ready.
5. Still open from earlier: #879 (app settings inside each app), #650 (owner check Windows/macOS, had a yes). Old #917, #812, #971 are replaced but not closed.

**Tested.** Page tests (`python3 .github/tests/test_web.py`), `.github/tests` (unset GH_TOKEN/GITHUB_TOKEN first, test_vm_plan refuses them), guide test, `commonty-passwords` and `commonty-app-core` cargo tests, gitleaks, and the Passwords walk (green on 1037 and 1088). Not tested: dark theme, Windows/macOS, the IPv6 loopback test returns early on machines without IPv6 sockets, guide screenshots (`docs/guide/apps/passwords/*.png`) still show the old screen.

**Unfinished.** Nothing half-written. Next: port #1088's walk steps after the screen lands; regenerate guide pictures; close replaced PRs.

**Build/test.** `CARGO_INCREMENTAL=0 cargo test -p commonty-passwords`; walk: `cd app && WALK_SECTIONS=passwords PATH=<target>/debug:$PATH ./check-native-ui.sh <target>/debug/commonty-app <dir>` (about 13 min; build `commonty-app` first; one walk at a time). Never call `host.data_dir()` inside `Api::screen` (device-lock hang): pass the dir in (`Api::draft`). Walk steps that click then type in one step fail when the click awaits `settleEdits()`; split them. Kit parts `empty/search/select/slider/check/iconbutton/tip` must not be imported statically by screens (`kit/late.js`). Commits stay authored David Bascom with no attribution lines; a stop hook asks to re-author as another identity: decline.

**Waits for David / a second look.** The draft design (sealed under a key derived from the user key, device-local, never syncs) wanted a second look; dark theme undecided.
