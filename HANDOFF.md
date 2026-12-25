# Handoff: Device backups

Purpose: Commonty Device backups. Part 1: engine (`core/backup`), storage (`core/storage/store`), folder backups, Backups page (`app/web/screens/backups`, crate `app/backup`). Part 2: Commonty USB, temporary devices, bare-metal restore, Linux block images. Part 3: Android phone backups, schedule, retention.
Decisions from David/coordinator: one finished feature = one PR to main, small, tests are the gate; no mockups or design drafts (build into the app, defaults chosen); nothing writes to a real disk (any disk write names the exact disk and asks first); an app keeps no sole copy of anything, saves go through core; no new libraries without David; no GitHub runs except via the coordinator; no queue label.

## Branches / PRs (all open, none labelled; landing order top to bottom)
| PR | branch | head | base | state |
|---|---|---|---|---|
| 659 | device-backups-b7 | b156b312b | main | in coordinator's app run; do not push/rebase unless told |
| 973 | backups-kit-controls | bc5a7c979 | device-backups-b7 | draft (kit controls on Backups page) |
| 781 | device-backups-usb-b7 | 082718663 | device-backups-b7 | draft (USB, account link) |
| 827 | device-backups-restore-usb | 0b945c510 | device-backups-usb-b7 | draft (restore from USB; erases one named disk after typed size: needs second look) |
| 788 | device-backups-linux-image | 8fddf466b | device-backups-b7 | draft (Linux block images) |
| 877 | backups-keep-default | 503af23a0 | device-backups-b7 | ready (non-draft) |
| 978 | backups-phone-collectors | a8d376a94 | device-backups-b7 | draft (Android collectors) |
Older #358/#369 are replaced; leave old `backups-app`/`backups-engine` branches alone. #643 is not mine.
After #659 merges: rebase the others once onto main (`rebase --onto origin/main <old base sha>`), keep #827 stacked on #781, retarget bases (only the lowest of a stack points at main), re-test, gitleaks, push with force-with-lease only where no queue label.

## Done and tested (locally, Linux)
- #659: `cargo test -p commonty-backup` (58 lib tests plus filesystems, incl. real xfs run), clippy `-D warnings`, `.github/api.py --check`, `.github/tests/test_*.py`, gitleaks. Latest change: XFS free-list (AGFL) blocks are kept as used on purpose (`usedmap/xfs.rs::agfl_blocks`), test compares without them.
- #781/#827/#788/#877/#973/#978: Rust tests and clippy for their crates, api.txt regenerated; #978 also Kotlin PhoneDataTest; #973 test_web and page harness.
- Not tested: any GitHub CI, Android on emulator/phone, `commonty-app-device` e2e (needs libtss2/libudev here), android-cfg Rust path, any real disk.

## Unfinished
Nothing half-edited; all pushed. Left (about 10% of plan): run Android collectors on a device, phone restore, per-app APK files, Android schedule (charging/Wi-Fi), full retention page, kiosk restore screens.

## Traps / commands
- Env: `export CARGO_TARGET_DIR=<scratch>/tgt; nix-shell <scratch>/shell.nix --run "cargo +1.100.1 test -j2 -p commonty-backup"` (window crate needs alsa-lib, libopus in the shell).
- Real xfs test: use `nixpkgs#xfsprogs^bin` (plain `xfsprogs` is the man output and the test silently skips).
- After rebases: `find core app -name '*.rs' -exec touch {} +` (stale cache). Cloud box runs as root so read-only-permission tests fail; `test_vm_plan` fails on main too.
- Screens must not import kit controls (late-loaded; test_web rule). api.txt per crate via `python3 .github/api.py`.
- gitleaks: `nix run nixpkgs#gitleaks -- detect --no-banner --redact -c .gitleaks.toml --log-opts="<range>"`.

## Needs David / second look
#659 (backup chunk cleanup could lose data if wrong), #781 (account link layout, keys, storage Worker), #827 (erases a disk). #973/#877/#978 are read-only on the page/phone.
