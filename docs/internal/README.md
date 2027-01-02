# Working on the code

Code, tests and OS use the same areas.

- `core/`: the system's own Rust, one Cargo workspace (the root `Cargo.toml`).
  - `cli/src/`: `commonty`, which the admin runs: `install/` (`stick`,
    `probe`, `install`, `finish`, `enrol`, `recover`), `releases/` (`release`,
    `manifest`, `approve`) and `fleet/` (`unlock`, `secrets`, `alerts`,
    `storage`, `tunnel`). `bin/commonty-agent.rs` takes releases on a box;
    `shared/` is what both use.
  - `storage/`: the storage layer, three crates: `core` (pure, proved in
    `proofs/code/`), `store` and `net`.
  - `backup/`: device backups' engine (`commonty-backup`): the snapshot
    record, trees, image streams and the extent map, used-block maps read
    from each filesystem's own records, putting files back (`files.rs`),
    restore planning, retention, the checks and the installer's erase permit.
    Storage is reached through its `BackupStore` trait.
    [Device backups](../design/device-backups.md).
  - `accounts/`: two crates: `core` (pure rules: usernames, the names log,
    organisations, storage limits; proved in `proofs/code/` and modelled in
    `proofs/model/Accounts`), `guests` (the guest accounts' rules, modelled in
    `proofs/model/Accounts/Guests.lean`) and `worker` (the users Worker, a Durable Object
    in Rust; `accounts/worker.nix` builds its wasm, `nix build .#accounts-worker`).
  - `mail/`: three crates: `core` (pure: addresses, aliases, the directory,
    pieces in order, the hold; proved in `proofs/code/` and modelled in
    `proofs/model/Mail`), `seal` (`commonty-mail`: the sealed format, opening,
    mail between members, the inbox index) and `box` (`commonty-mail-box`, a
    box's fetcher). [Mail](mail.md).
  - `git/`: five crates: `core` (pure: names, the fold of signed tips;
    modelled in `proofs/model/Git`), `remote` (`commonty-git`:
    `git-remote-commonty` and `git-lfs-commonty`, which reach the app, the
    records, the app's side), `view` (reading repositories with gitoxide,
    and search), `box` (`commonty-git-box`, a box's git service) and
    `testing` (tests only: `commonty-test-agent`, answering for devices
    whose keys are in files).
    [Git](../design/git.md).
  - `ai/`: Commonty AI ([ai](../design/ai.md)). `runtime` (`commonty-ai-runtime`):
    the local-model runtime shared with Dictation: the signed model list,
    the store, backends, the scheduler. `engine` (`commonty-ai-engine`):
    llama.cpp and whisper.cpp over one ggml, vendored and linked in. `device`
    (`commonty-ai-device`): models on this device, in a process of their own.
    `faces` (`commonty-ai-faces`): where faces are in a picture, and numbers that
    tell two apart, by a model that can be exchanged.
    `core` (`commonty-ai`): routing, providers, chat records, the endpoint's
    shapes, a box's attestation.
  - `games/`: game servers ([games](../design/games.md)). `catalogue/`:
    `resolve.py` makes `core/src/catalogue.json` (every recipe) from Pelican's eggs and
    `curated.json` (what eggs do not say: ports, memory, world folders, mods,
    RCON, the game's commands), and the app's `app/web/screens/games/`
    `library.json` and covers; run by hand, the result committed. `core`:
    the pure rules (the catalogue's checks, the settings form, who may do
    what, chipping in, auto-stop). `mods`: Modrinth and Thunderstore,
    read and fetched. `runner`: `commonty-game-runner`, what
    runs inside a game server's VM; `guest.nix` is that VM's image.
  - `projects/`: Projects ([projects](../design/projects.md)), one crate,
    `commonty-projects`: the engine-neutral store (registers merged by
    stamp, role judging), numbers from signed blocks, cycles and the other
    timer rules, the filter language and search, lists and boards, and the
    window's `projects` actions (`workspace.rs`). What keeps it is behind two
    interfaces (`Log`, `PersonalFile`): core's saves in the app
    (`app/projects`), memory in the tests (`local.rs`).
  - `monty/`: `api` (`commonty-monty-api`: what an app publishes to Monty,
    the manifest, state and index shapes, the validators, the contract kit, the
    device's index and its shortlist; no model, no network).
    [Monty](../design/monty.md), [make your app known](../design/monty-app-guide.md).
  - `rust.nix`: how Nix builds the workspace.
- `app/`: the app (Tauri 2), crates in the same workspace: `core` (pure:
  releases, locking, the window's commands, the config audit), `keystore`
  (where the device key is kept on each system), `authn`, `agent`
  (Developer settings: the requests programs may make, the socket or pipe,
  the `commonty` command; [agent](../design/agent.md)) and `tauri` (the
  window and the rest); `web/` is its page and `isolation/` the frame its calls pass.
  `nix build .#commonty-app` makes it for Linux (the window's crate with Cargo
  in one derivation: Tauri's build scripts do not survive per-crate builds);
  `.github/workflows/app.yml` tests it on Windows, Mac and Linux, compiles it
  for Android, and builds the installers for a release ([releases](releases.md)).
- `os/`: the NixOS system.
  - `base/`: what every box runs. `box.nix` makes one box from the fleet's
    settings and the box's facts file (`options.nix`). Its parts: `system/`
    (the machine and how it boots), `access/` (logins, secrets, the tunnel),
    `disks/` (layout, and `unlock/`), `updates/` (taking releases), `alerts/`.
  - `services/`: what a box runs when the fleet turns it on: `storage/`,
    `mail/`, `git/`.
  - `installer/`: the stick.
- `workers/`: the Cloudflare Workers, JavaScript. `unlock/`: the unlock
  service, one file with no libraries; `serve.mjs` runs the same code on an
  ordinary machine for tests. `alerts/`: the alerts service; it uses the unlock
  service's signature checks. `storage/`: the storage service: relay, repair
  leases, spot checks. `mail/`: the mail service: Email Routing into the
  sealing hold, the address directory, notices.
- `proofs/`: Lean. `model/`: the storage and accounts models. `code/`: the Rust
  of `core/storage/core` and `core/accounts/core`, translated by Aeneas and
  proved.
- `fleet/`: this fleet's data. `fleet.json`: its public keys and where its
  services are; `boxes/`: each box's facts and public keys; `secrets/`: each
  box's sops file; `recovery/`: each box's sealed recovery copy.
- Rust builds through crate2nix: every crate, each dependency included, is its
  own cached build, so a change rebuilds only the crates it touches.
  `Cargo.nix` is generated from `Cargo.lock`: after changing dependencies, run
  `nix run .#cargo-nix` and commit it. Cargo's own release builds use the
  `app` and `worker` profiles.
- `tests/`: virtual machines booted and driven. A test is `<area>/<name>.nix`,
  the machines, and `<name>.py`, what happens to them. Those that install a box
  share `lib/installed.nix` and `lib/installed.py`.

## Tests

Run one with `nix build .#checks.x86_64-linux.<name> -L`, or all of them with
`nix flake check -L`.

VM tests gate on GitHub: the `vm` workflow runs each one in a job of its own
on GitHub's runners, and its `vm-required` job is a required check
([repository-ci.md, VM tests](../design/repository-ci.md#vm-tests)).

| Name               | Shows                                         |
|--------------------|-----------------------------------------------|
| `access`           | Who can log in, and what the firewall lets by |
| `install`          | An empty disk becomes a box                   |
| `enrolled`         | A box installed and enrolled, kept for reuse  |
| `alerts`           | What a box reports, and the mails sent        |
| `storage-boxes`    | Boxes in two homes keep, repair and prove files |
| `unlock`           | Opening the disks, and refusing to            |
| `secrets`          | A box opens its own secrets and no other      |
| `worker`           | The unlock, alerts, storage and mail services' tests |
| `releases-switch`  | Signed releases, and undoing bad ones         |
| `releases-restart` | The same, where a restart is needed           |
| `whole`            | One command, from a stick to a proven box     |
| `sha1`             | A box on a TPM with only SHA-1                |
| `scripts`          | The shell scripts lint                        |
| `cli`              | The admin's command and the agent: unit tests |
| `storage`          | Storage: unit, property, crash, simulation    |
| `backup`           | Device backups' engine, used-block maps against each filesystem's own tools |
| `accounts`         | Accounts: the rules' property tests, the Worker's logic |
| `mail`             | Mail: the rules' property tests, sealing and opening, the box's fetcher |
| `mail-config`      | A box takes mail only when it stores, the fleet and its secrets say so |
| `mail-vm`          | A message sealed in the hold, taken by a box, opened by the member |
| `git`              | Git: the rules' property tests, stock git end to end, the box serving signed tips |
| `git-vm`           | A box serving a public repository, cloned over HTTP from another machine |
| `app`              | The app's crates' tests, and its config audit |
| `photos-video`     | Photos' video player in Chromium, on phone-like samples |
| `long-lists`       | Files' and Mail's long lists in Chromium: only the rows near the view laid out, all of them to find and focus |
| `ai`               | AI: the runtime, routing, providers, chat, rules, allowance, the endpoint |
| `app-states`       | An app's pages in Chromium, filled, empty, refused and not answered yet, at three sizes: nothing blank, cut off or over anything else |
| `kit-picker`       | The kit's picker in Chromium: beside what was pressed, inside a 900x600 window and a phone's, by keyboard, 1,000 entries |
| `games`            | Game servers' rules, and the runner's unit tests |
| `projects`         | Projects: merging, roles, guests' triage, numbers, timer rules, filters |
| `games-guest`      | A game server's VM image evaluates            |
| `games-vm`         | The runner in a VM: a stand-in game installed, run, saved, stopped |
| `games-mods-vm`    | Mods in a game server's VM, by file and by id: in, ordered, off, out, and never outside the game's folder |
| `games-rebuild-vm` | A server made by box release 0.48 rebuilt on this one: its world, settings, mods and backups, no room for it, and the power cut on either side of the record |
| `transport-copies` | Copies in different homes with no Worker or controller, a site up through any front door while a copy's box is stopped, copies beating with the Cloudflare relay blocked |
| `network`          | Private networks: rules, names, router, in-app stack |
| `network-vm`       | A member's network across two homes: VMs, a database standby, a guest, a stranger, a removed member |
| `monty-api`        | Monty's registration crate: manifest, state, index, validators, contract kit |
| `monty-ui`         | The screens' side: `data-monty` control marks and the state hook |
| `popups-window`    | Popups, menus and lists beside a button in Chromium, from a phone's size to a wide window: inside the window, as large as what is in them, and put right when it grows |
| `monty-corner`     | Monty's button in Chromium: tucked, not a pixel of him; the strip brings him back |
| `photos-compare-window` | Comparing photos in Chromium: looked at in the same place, kept or not by key, press and swipe, nothing in Trash but what the last page showed; Clean up: many groups approved at once, those not looked at left out, and one Undo |
| `tree-window`      | The tree of a sidebar in Chromium: folders open and close by key and press, a row is dragged into another and never into itself, and Docs' pages are in it |
| `docs-window`      | Docs in Chromium with the real guides: folders fold, a guide has the window's width at every size, results are short and one pressed opens |
| `tips-window`      | A list in Chromium: a tooltip shows what is cut off, and a click where it lies reaches the row there |
| `widths-window`    | Every app's settings in Chromium at five widths: they reach across the window, sections side by side where two fit |
| `tv-window`        | The app on a TV in Chromium: let in, gone through and played by a remote's keys alone; nothing left once it is removed |
| `reading-window` | The text in an open picture and a scanned page, in Chromium on a desktop and a phone: on its letters at any size, taken, translated in its place, what reads fetched at a press alone |
| `translate-window` | Translate as every app has it, in Chromium on a desktop and a phone: a mail, a drawn mail, a file, lines; the original as it was, nothing saved, the files at the first press, no mark-up from a translation |
| `editor-window`    | The text editor of every app: Markdown in and out letter for letter, then the whole of it in Chromium: typing, the "/" menu, keys, files, a phone's width, the lock |
| `extension-window` | The browser extension in Chromium, the small set: offered, filled, saved, refused elsewhere, locked, eight pages like real ones; its finder on every form |
| `cargo-nix`        | `Cargo.nix` matches `Cargo.lock`              |
| `proofs-current`   | The proofs were extracted from the Rust in this tree |
| `storage-config`   | A box stores only when fleet, facts and secrets say so |
| `public-facts`     | No public file names a person or a place      |
| `fleet-keys`       | Every admin key is a release key (declared accounts) |
| `docs-links`       | Every relative link in the docs resolves      |
| `arm`              | An ARM box evaluates                          |

The tests that need an enrolled box start from the one `enrolled` leaves, so it
is installed once. Each test takes a few minutes and several gigabytes of memory.

[Publishing releases](releases.md) · [Checking the proofs](proofs.md) · [Mail](mail.md) · [The test account](test-account.md) · [The scheduled restore test](restore-test.md)
