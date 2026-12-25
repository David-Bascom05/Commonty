# Handoff: Monty W2 (registration API) and the combined Monty branch

**What it is for.** `docs/design/monty.md`, Build plan W2: the small crate every app implements to become known to Monty (`core/monty/api`, `commonty-monty-api`): manifest, places, controls, actions with effect classes and undo, routines, state schema, index shapes, validators, a mock app, fixture registries, a contract-test kit, a `monty-debug` tool, the device's index store and shortlist, and the screens' control marks and state hook (`app/web/kit/monty.js`). Later I also assembled all of Monty into one branch. David's wishes: keep the first PR small so the others can build on it; never wait on another PR; merges not squashes; no queue label from me, the coordinator queues; no attribution lines in commits or PRs; a flaky test is a bug.

**Branches and PRs (all landed or closed).**
- #378 `monty-w2`, head 673895b8d, base main: merged (types, validators, fixtures, mock, kit, debug tool, guide).
- #401 `monty-w2-pr2`, head abc8ec86d, base `monty-w2`: closed unmerged, but its commits are in main through #457 (index store, shortlist, `monty.js` hooks, phrasings check).
- #457 `monty-all`, head cf8c23eb7, base main: merged. Every Monty stack merged into one, plus `core/monty/all` (one registry, `live()`, `space_without`), the Monty checks in `os.yml`, Passwords live.
- Nothing unpushed, nothing in progress. No PR 3 was opened: no workstream asked the crate for a change.

**Done and tested.** Cargo tests of every Monty crate, mail, app-core, decision-eval; window Node tests; Nix checks `monty-api`, `monty-all`, `monty-ui`, `monty-window`, `monty-w9`, `monty-w9-ui`, `monty-w8`, `monty-docs`, `monty-eval`, `projects-monty`, `pages-monty`; clippy on 1.100.1 with `-D warnings`; `api.py --check`; `.github/tests`; gitleaks.

**Not tested.** `app/tauri` and the `app/web` changes (the corner sends a screen's registered state and the list of switched-off apps) were never compiled or walked: no GTK in the cloud container. Git's and Mail's Nix checks, and the app, walk and VM checks, were not built.

**Unfinished, next steps.**
1. Build `commonty-app` and walk the corner button, the panel with no model ("No model is available here right now") and a switched-off app.
2. Help is not in `live()`: it needs the docs bundle (`commonty-monty-docs-bundle`) built at app build time and a Help screen route.
3. Music, Dictation, the AI app, Pages and Projects manifests are written but listed in `NOT_YET` in `core/monty/all/src/lib.rs`; when an app lands, move its name to `PRESENT`.
4. No model runtime is wired: Monty answers "no model" and offers lists.
5. Requests the manifests use that agent.md does not list yet (`settings.setApp`, `docs.search`, music, git pulls/issues, files.move, git.star) are added through `RequestSet::with`; each belongs in agent.md's list.

**Traps.** After merging stacks, `Cargo.toml` gets duplicate workspace members and `tests/default.nix` can be mangled by a union merge: check both, then `cargo metadata`, `nix run .#cargo-nix`, `python3 .github/api.py`. Do not push to a branch with the queue label. A `StateSchema` field change breaks W5 to W9 (they build it by hand): the crate's types are a frozen promise. Docs-knowledge evaluation cases follow `docs/guide` wording and fail when it changes. `nix build .#checks.x86_64-linux.<name>` builds one check; never `nix flake check`.

**Waits for David.** Adding the unlisted requests to agent.md; whether the docs bundle is embedded in the app; closing the question of Settings, Apps switches for organisation spaces (the window sends the switched-off list; an organisation's own Monty switch is W1's).
