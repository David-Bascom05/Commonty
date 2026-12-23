Status (2026-12-23): stopped early and handed to another agent: unfinished notes, a layer check with today's 19 wrong dependencies (`.github/layers.py`, `.github/tests/test_layers.py`), no design yet, no hostile-app test, no fast lane.

# Layers: the wall between core and apps

## What is in the branch

- `.github/layers.py`: each workspace crate's layer. Core, then the app's own
  core (`app/core`, `app/device` and the like), then the apps, then the window.
  Nothing depends on what is above it, apps not on each other, and only tests
  use the test fleets. The placement of CI, compute, organisations and the
  agent in core is a first proposal, not decided.
- `.github/tests/test_layers.py`: fails on a new wrong dependency, on a listed
  one that is gone, and on a crate with no layer. Passed here with
  `test_units.py`; the other workflow tests were not run.
- `.github/units.py`: `graph()` can leave dev-dependencies out.
- Loose end: `layers.py` run by itself fails, because an old `main()` is left
  below the new one. The tests do not use it.

## Notes for whoever takes it on

- PR #513 (`accounts-wire`) moves the visibility rule into
  `core/accounts/wire`, which still depends on `core/git/core`.
- `core/storage/net` needs games and movies for `game.rs` and `convert.rs`,
  which its box binary wires up (`bin/commonty-storage-box.rs`, `link.rs`).
- The workflow tests run on every queue run (`os.yml`, job `checks`), so the
  layer test needs no wiring there.
- What stops a bad app at run time: not audited.

## Prior art

Read through a summarising fetch tool by a helper agent: check wording against
the source before quoting.

- Android gives each app its own user and process:
  <https://source.android.com/docs/security/app-sandbox>
- Fuchsia: no access without a declared route:
  <https://fuchsia.dev/fuchsia-src/concepts/components/v2/capabilities>
- Chromium checks include rules mechanically, and assumes renderers can be
  taken over:
  <https://chromium.googlesource.com/chromium/src/+/main/buildtools/checkdeps/README.md>,
  <https://chromium.googlesource.com/chromium/src/+/main/docs/process_model_and_site_isolation.md>
- VS Code's extension host is a separate process with the editor's full rights,
  so a process split alone is not a wall:
  <https://code.visualstudio.com/docs/configure/extensions/extension-runtime-security>
- Workers bindings give code a handle, never the credential:
  <https://developers.cloudflare.com/workers/runtime-apis/bindings/>
- Bazel targets are private unless opened:
  <https://bazel.build/concepts/visibility>
- Erlang restarts failed children, with a limit:
  <https://www.erlang.org/doc/system/sup_princ.html>
- AWS cells and static stability:
  <https://docs.aws.amazon.com/wellarchitected/latest/reducing-scope-of-impact-with-cell-based-architecture/what-is-a-cell-based-architecture.html>,
  <https://builder.aws.com/content/3K9SiqiJ369TGkkGzqPM95BuYWI/static-stability-using-availability-zones>
- SQLite's long-term promise: <https://www.sqlite.org/lts.html>
- Sandstorm's grains and granted capabilities: <https://sandstorm.io/how-it-works>
- Warnings: Nextcloud says its apps are not isolated from each other
  (<https://nextcloud.com/security/threat-model/>); Umbrel's Portainer app runs
  privileged on the host's network
  (<https://raw.githubusercontent.com/getumbrel/umbrel-apps/master/portainer/docker-compose.yml>).
