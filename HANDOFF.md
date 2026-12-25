# Handoff: apps save through core

**What for.** Whatever can hold the only copy of a person's data belongs in core, never in an app. Each app's saves go through one place, `app/device/src/saves.rs`; `WRITES` in `.github/tests/test_layers.py` lists where an app still writes by itself and may only get shorter. Read `docs/design/layers-saving.md` first.

**The user's wishes and decisions.** Saving stays as fast as before. No save waits for a sync or is refused because of one. Nothing is written while locked; before a lock the window hands over what is unsaved, for at most 300 ms. Older data still opens, and going back to the released app loses nothing. Paired TVs and remembered Allows stay outside core's saves; Git stays as it is. One finished feature is one small PR to `main`; its tests are the gate. PR and commit texts say only what the code does now.

## PRs, in the order they land
All ready, each on the one before, in one line with `main` at `499a8ddc4`.

| PR | Branch `claude/core-saves-…` | Head | Base |
|---|---|---|---|
| #1040 Mail, and `saves.rs` | `mail` | `8fa03dd16` | `main` |
| #1041 Computers | `computers` | `c3d3f944c` | #1040 |
| #1042 Pages | `pages` | `ab2c7ed1c` | #1041; holds #1066, which lands first |
| #1043 Passwords | `passwords` | `2a0a7b486` | #1042 |
| #1044 Photos | `photos` | `bdabc3c74` | #1043 |
| #1045 Movies, Games, Music | `movies-games-music` | `9877366b5` | #1044 |
| #1046 Monty | `monty` | `37f6451fb` | #1045 |

- They replace #676, #689, #727, #884, #889, #890, #891 (closed). A change to one goes up by merging each branch into the next.
- `claude/mail-kit-drafts` (`f4117b8bd`) is an older join of Mail's drafts with #810 (the kit's look). Not on `main`: redo it from there if #810 is still wanted.
- #1080 (albums, another session) builds on #1044.

## Tested
- On these heads: the repo's checks on all seven. On the top one (#1046): the tests of Mail, Projects, Music, Passwords, Photos, Movies, Games and the window's crate (one Photos test refuses to run as root); clippy; the browser tests; `--agent-test`; the real-window walk through Mail and most of Passwords, then stopped; gitleaks.
- Before the last change to `saves.rs` and `merged.rs`, and before `main` was joined in: storage, device, Pages and Computers, 940 with protection off and 1,017 on; all test builds compiled for Windows. After it, only the `saves` tests ran in the device crate.

**Not tested:** those whole suites and the Windows check on these heads; each PR's own tests at its own head; the Nix build; locking on a real Mac, Windows PC or phone.

## Next steps
1. Run the suites under "Not tested" on #1046, then each PR's own.
2. The reviewer reads what is new in #1040: typing while a draft is read again, attached files under random names, no file let go while a draft cannot be read, a text saved again after a removal that waits, `made_from` in `saves.rs`, `gone` in `merged::read_by`. Also new: Passwords' import, all or nothing (#1043).
3. Land #1066, then the seven in order.

## Commands
- Tests: `cargo test -p commonty-storage -p commonty-app-device -p commonty-app-pages -p commonty-app-computers --features commonty-app-device/testing`; with protection on add `,commonty-storage/home-loss-protection,commonty-app-device/home-loss-protection`. Some need `target/debug/commonty` (`cargo build -p commonty`).
- Checks: `python3 -B .github/tests/test_layers.py` and its neighbours; `python3 .github/api.py` rewrites the `api.txt` files.
- Browser: `tests/web/lists-test.sh`, `tests/errors/errors.sh`. Window: `commonty-app --walk` under Xvfb, `WALK_SECTIONS=mail,passwords`; read its exit code.
- Windows: `cargo clippy --target x86_64-pc-windows-gnu --all-targets -p …` with mingw installed.

## Traps
- `commonty_app_device::testing` exists only on Unix: tests that use it need `#[cfg(unix)]`. #1066's own branch lacks that; #1042 has it.
- Two checkouts sharing one `target` give false errors, such as a function not found. Use one, or touch the file.
- In the walk, a step's top-level `const` clashes with another step's.
- Storage takes the same bytes made from the same version for one save given twice; `made_from` is there for that.
- `packages_in_storage` needs `skopeo`. Storage's upload power-cut test takes over 6 minutes with protection on; not looked into.
- A record already deleted in storage goes on from its last text when changed, and `update_joined` writes nothing if the bytes are the same: an Undo uses `update`.

## Waits for the user
A Lock pressed by hand asks about an unsaved Passwords entry or Pages text, as `main` does; locks that come by themselves never ask. Keep it so?

Still outside core's saves: Git, Photos' note of where a backup or import continues, Movies' ratings when storage refuses, the Music server's login, and a file put into a page until storage has it.

Private points: told to the coordinator.
