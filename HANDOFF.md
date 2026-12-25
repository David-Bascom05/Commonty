# Handoff: Commonty Games (written 2026-12-25)

**For:** Games, so a member can run game servers on their boxes from the app. The owner's wishes: screens instant (covers there on opening, nothing blank while scrolling), a game opens as a card over the blurred library, a real text console, errors that say what is true and what helps, a new server has its owner alone. Decided: no screen lists all members (invite by exact username); no new library without the owner; Steam's covers are fetched, never shipped (its terms), our own drawings where Steam has none. Author `David Bascom <bascomdavid@gmail.com>`, no attribution lines.

**Open PRs, in landing order** (all ready, none labelled `queue`; already in main: #865 #747 #748 #785 #930):

| PR | branch | head | base | gives |
|---|---|---|---|---|
| #945 | games-no-room | 5362e8046 | main | "no room" in numbers (needs the controller deployed) |
| #924 | games-covers-2 | 232ea66fc | #945 | covers |
| #933 | games-console | 8a0e59c72 | #924 | console |
| #835 | games-search-stop | cfdb4ba0f | #933 | search; stop from Settings |
| #1048 | games-covers-late | 13e2ed0de | #835 | covers also with no frame drawn; steadier walk timing |
| #1089 | games-box-silent | dc20060d9 | #1048 | one "box did not answer" line |
| #1003 | games-owner-alone | ed7b13262 | main | a new server's name gets a random ending; land before Games is released |
| #820 | games-upload-7 | 3c713e878 | main | upload a world |
| #821 | games-hold | c71da25c9 | #820 | a stopped game stays stopped; needs a box release |
| #825 | games-move | 96abf836d | #821 | move a server; needs controller and box/game image release |
| #846 | games-short-warn | aebef3284 | #825 | warning before a forced stop; needs a box release |

The coordinator's lander had #945–#835, #1048 and #820 in landing groups (`together-games*`); it may push to these branches, so fetch first and never force. #821, #825, #846 are held for the box release.

**Tested:** unit tests, clippy (1.100.1), page tests, gitleaks on each head; the screen walk (Games section, stand-in data and cover art) at the top of the chain (82 screens) and of the second stack; the two-box harness (`app/games/examples/fleet_e2e.rs`, on #825's stack). **Not tested:** any real box or VM, real Steam art over a network, #820/#825 against app 0.14 (on #825: a 0.14 device may not see that a move is under way and could keep the new box's empty world as newest), #846's wiring in the compute program.

**Unfinished:** nothing half-written. Next: (1) after the chain lands, rebase #1003: conflicts in `app/games/src/games.rs` `create()` (keep the random ending and #945's `refused`) and `walk.rs`. (2) The second stack (#820…#846) conflicts with the first in games.rs, games.js, walk_games.rs, controller games.rs; rebase it after. (3) Not built: a guest's device reaching a server (waits on the decisions below), organisation-owned servers, moving mods and passwords, custom games, paging the guest ledger.

**Build and test:** `export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0`; `cargo +1.100.1 test|clippy -p <crate>`; `python3 .github/api.py`; `.github/tests/test_*.py` (unset `GITHUB_TOKEN`/`GH_TOKEN`); `node --test tests/web/app.test.mjs`; walk: build `commonty-app`, then `WALK_SECTIONS=games xvfb-run -a -s "-screen 0 1280x800x24" dbus-run-session -- target/debug/commonty-app --walk` with a throwaway HOME and XDG dirs.

**Traps:** one device test (`a_sync_that_failed_part_way_is_not_whole`) fails only as root. The walk's stand-ins can lie (they listed people on new servers until #1089). `DrawsFromDeviceGit` (not Games) has failed with several walks at once. The disk allowance fills from `target/`.

**Waits for the owner:** (1) replace the guest day pass with the guest's device in the users log plus a live grant? (recommended yes); (2) may a guest read the whole guest ledger? (no, own entries); (3) may the storage Worker learn guest device keys and relay? (yes, keys only); (4) add a deep-link library for invite links? (not yet). One private point, told to the coordinator.
