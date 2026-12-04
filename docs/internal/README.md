# Working on the code

Code, tests and OS use the same areas.

- `nix/`: the OS. `box.nix` makes one box from the fleet's settings and the box's
  facts file (`options.nix`). Its parts: `system/` (the machine and how it
  boots), `access/` (logins and secrets), `disks/` (layout and unlocking),
  `updates/` (taking releases). `installer/` is the stick.
- `cli/src/`: `commonty`, which the admin runs: `install/` (`stick`, `probe`,
  `install`, `finish`, `enrol`, `recover`), `releases/` (`release`, `manifest`,
  `approve`) and `fleet/` (`unlock`, `secrets`). `bin/commonty-agent.rs` takes
  releases on a box; `shared/` is what both use.
- `workers/alerts/`: the alerts service; it uses the unlock service's signature
  checks.
- `workers/storage/`: the storage service: relay, repair leases, spot checks.
- `workers/unlock/`: the unlock service, one file on Cloudflare with no
  libraries. `serve.mjs` runs the same code on an ordinary machine for tests.
- `fleet.json`: the fleet's public keys and where its services are.
- `storage/`: the storage layer, three crates: `core` (pure, proved in
  `verify/`), `store` and `net`.
- `accounts/`: accounts, two crates: `core` (pure rules: usernames, the names log,
  organisations, storage limits; proved in `verify/` and modelled in
  `proofs/storage/Accounts`) and `worker` (the names Worker, a Durable Object in
  Rust; `accounts/worker.nix` builds its wasm, `nix build .#accounts-worker`).
- `app/`: the app (Tauri 2), three crates: `core` (pure: releases, locking, the
  window's commands, the config audit), `keystore` (where the device key is
  kept on each system) and `tauri` (the window and the rest); `web/` is its
  page and `isolation/` the frame its calls pass. `nix build .#commonty-app`
  makes it for Linux (the window's crate with Cargo in one derivation: Tauri's
  build scripts do not survive per-crate builds); `.github/workflows/app.yml` tests it on Windows, Mac and
  Linux, compiles it for Android, and builds the installers for a release
  ([releases](releases.md)).
- Rust builds through crate2nix: every crate, each dependency included, is its
  own cached build, so a change rebuilds only the crates it touches.
  `cli/Cargo.nix`, `storage/Cargo.nix`, `accounts/Cargo.nix` and `app/Cargo.nix` are generated from `Cargo.lock`:
  after changing dependencies, run `nix run .#cargo-nix` and commit them.
- `tests/`: virtual machines booted and driven. A test is `<area>/<name>.nix`, the
  machines, and `<name>.py`, what happens to them. Those that install a box share
  `lib/installed.nix` and `lib/installed.py`.

## Tests

Run one with `nix build .#checks.x86_64-linux.<name> -L`, or all of them with
`nix flake check -L`.

| Name               | Shows                                         |
|--------------------|-----------------------------------------------|
| `access`           | Who can log in, and what the firewall lets by |
| `install`          | An empty disk becomes a box                   |
| `enrolled`         | A box installed and enrolled, kept for reuse  |
| `alerts`           | What a box reports, and the mails sent        |
| `storage-boxes`    | Boxes in two homes keep, repair and prove files |
| `unlock`           | Opening the disks, and refusing to            |
| `secrets`          | A box opens its own secrets and no other      |
| `worker`           | The unlock service, with real SSH signatures  |
| `releases-switch`  | Signed releases, and undoing bad ones         |
| `releases-restart` | The same, where a restart is needed           |
| `whole`            | One command, from a stick to a proven box     |
| `sha1`             | A box on a TPM with only SHA-1                |
| `scripts`          | The shell scripts lint                        |
| `cli`              | The admin's command and the agent: unit tests |
| `storage`          | Storage: unit, property, crash, simulation    |
| `accounts`         | Accounts: the rules' property tests, the Worker's logic |
| `app`              | The app's crates' tests, and its config audit |
| `cargo-nix`        | `Cargo.nix` matches `Cargo.lock`              |
| `proofs-current`   | The proofs were extracted from the Rust in this tree |
| `storage-config`   | A box stores only when fleet, facts and secrets say so |
| `public-facts`     | No public file names a person or a place      |
| `arm`              | An ARM box evaluates                          |

The tests that need an enrolled box start from the one `enrolled` leaves, so it
is installed once. Each test takes a few minutes and several gigabytes of memory.

[What is built and proven](status.md) · [Publishing releases](releases.md) · [Checking the proofs](proofs.md)
