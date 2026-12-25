# Handoff: Friends

**What it is for.** A person asks another by exact username or by a link, the other accepts, and both can then pick each other wherever something is shared. Design: `docs/design/people.md` (on the branches below).

**David's wishes and decisions**
- No more drafts to approve: "I will look through it once it's in the app."
- Settled for him by the coordinator: anyone who knows the exact username may ask, with the settings "only by my link" and "nobody". Requests are sealed, with blind one-time tokens. Who is on and what they play comes later. No parental controls. Guests have no friends yet. It lives in the account menu with a count, no Home tile. No list of all users anywhere.
- Small PRs; one that needs a service live or touches keys says so in its text, and the coordinator looks at that one.

**Branches and PRs**, landing in this order. All are open drafts, no labels, no Actions runs; `X` = `claude/commonty-friends-opus-wkydtn`.

| PR | Head | Base | Holds |
|---|---|---|---|
| #885 | `X` | `batch-fixes-7` | `core/people`: the records and the sealed request; the design |
| #898 | `X-2` | `X` | the boxes' inbox, the users Worker's tokens. Touches keys, needs going live |
| #925 | `X-3` | `X-2` | `app/people`, the screen, the menu's count, the site's `/friend/` page. Touches keys |
| #944 | `X-4` | `X-3` | `app/web/shared/people`: the picker, in Games' invite, shared albums, adding to an organisation |

**Where it stopped.** All four parts are written, committed and pushed; there is no WIP. `batch-fixes-7` is now in main, and main has moved on. By a trial merge with main at `499a8ddc4`, #885 and #898 merge clean; #925 and #944 conflict.

**Next step**
1. Point #885 at main. Merge main into each branch in order (no squash, no force push).
2. Conflicts in #925: `.github/app-build.sh`, `.github/workflows/app.yml`, `app/core/src/commands.rs`, `app/isolation/index.js`, `app/tauri/{capabilities/main.json,src/lib.rs,src/services.rs}`, `app/web/{app.js,kit/header.js}`. #944 has these and `app/games/src/games.rs`, `app/tauri/src/walk.rs`, `screens/games/games.{js,css}`, `screens/photos/photos.js`.
3. Run the checks below again: every result here is from before that merge.

**Going live** (nothing is deployed): the users Worker with `ALLOWANCE_SEED`, then a box release, then the site page with the next site deploy. Until then a request waits on the device and the screen says so.

**Tested** in a Linux container
- Tests of people, app-people, app-core, app, games, photos, org and device; clippy `-D warnings` on the crates changed; docs links; site tests; the door test (on #925).
- `--walk` in the real window, desktop and phone: shell (57 screens), games (79) and settings with organisations (178), no errors. Photos: the album and people steps hold; three video steps do not, as that machine has no H.264 or HEVC. One CSS line, the width of the picker in Photos, came after the walks.
- `test_vm_plan.py` has one error, the same on the old base (the container's token).

**Not tested**: CI, Nix builds, Android compile (the QR scan was never compiled), macOS, Windows, a phone, real boxes or Workers.

**Traps**
- The album test in `app/photos/src/e2e_album.rs` and `a_sync_that_failed_part_way_is_not_whole` in `app/device` fail as root; run them as an ordinary user.
- Photos' tests need `cargo build --profile test -p commonty --bins` first.
- A member's storage owner key is not their account key: a request goes to the storage one.
- Someone let into an album from outside gets its keys in `Device::shared_maintenance`, one item a minute, not in `sharedSync`.
- Screens' CSS must not restyle shared classes such as `.card`; the core config test refuses it.
- After dependency changes: `nix run .#cargo-nix`; after changes to public functions: `python3 .github/api.py`.
- Walk: `cargo build --profile test -p commonty-app -p commonty-app-people -p commonty-loopback -p commonty-git --bins --lib`, then `WALK_SECTIONS=shell xvfb-run -a dbus-run-session -- target/debug/commonty-app --walk`, with HOME and the XDG folders pointed at an empty folder (environment as in `app/package.nix`). Sections: shell, games, photos, settings, org.

**Waits for a second look**
- Coordinator: the keys in #898 and #925, and when the services go live.
- In #944, a shared album can now take someone from outside its family or organisation, for that album alone. This came with the picker; David has not been asked about it.
- One private point, told to the coordinator.
