# Handoff: Monty W5 (Files, Photos, Movies)

## What it is for
Workstream 5 of `docs/design/monty.md`: what Files, Photos and Movies publish to Monty (places, controls, actions, routines, screen state, index of the member's things), with phrasings and contract tests. David's decisions that apply: item titles and one-line descriptions are published by default (Files, Photos, Movies); org admins may switch Monty off in their space; nothing is published from hidden or trashed photos; actions go through the agent's request names (no second path); no waiting on other workstreams, stack and fix mismatches when they land.

## Branches and PRs (landing order)
| # | branch | head | base | state |
| --- | --- | --- | --- | --- |
| 376 | monty-w5 | 2603e216 | monty-w2 (#378, merged) | complete; head is in `monty-all` and main |
| 397 | monty-w5-screens | 13e14bf6 | monty-w5 | complete; same |
| 407 | monty-w5-eval | cf65eb3b | monty-w3 (#380, merged) | draft, NOT ready |

Check first: main already holds the heads of #376 and #397 (through `monty-all`), but `core/monty/w5` on main lists only `files.rs`, `lib.rs`, `routes.rs`, tests and `api.txt`; the Photos and Movies modules and `phrasings.rs` of the branches may have been moved or reshaped by the integrator. Compare `origin/monty-w5-screens` with main before doing anything.

## Done and tested
- Manifests, `MontyApp` impls (state, index) for Files, Photos, Movies on W2's `commonty-monty-api`; 13 tests in `core/monty/w5/tests/contract.rs` (W2's `check_app` and `check_registry`, 5+ phrasings per place/routine/action, path normalisation, hidden photos never shared, index origins, route table, `data-monty` marks match the manifests). Clippy `-D warnings` clean, `api.py --check` clean, `Cargo.nix` unchanged.
- Screens: `data-monty` marks in files.js, photos.js, movies.js, sidenav kit; Movies takes `tab` and `title` route parameters; `routes.rs` maps place + item to the window's `go(screen, params)` (items checked).
- Not tested: the JS in a browser or the walk (only syntax-checked); the Tauri side.

## Unfinished
- #407: 158 evaluation cases and fixture `files+photos+movies@v1` (generator `core/monty/w5/eval-gen.py`, run `python3 core/monty/w5/eval-gen.py tests/monty`). W3's `check` passes (oracle 100%) but W3's `gate` fails against its stand-in `floor` line (overall 44.12% vs 46.18%, wrong-action 9.79% vs 9.43%); the line may be raised, never lowered. Next step: when a model line is recorded (W3 PR 2), regenerate, run `cargo run -p commonty-decision-eval -- gate`. Main has `tests/monty/eval/w5.jsonl`; check whether it came from here.
- W1's window event `monty-go {place, item}` has no listener; it should call `routes::open_place` (a Tauri command beside `monty.rs`) and pass the result to `go`. Not written (W1's files, cannot compile the app here).

## Faults, traps, commands
- Actions: Movies has none (agent.md has no Movies request). Files has `files.list` and `files.delete` (risky, no undo; the app has no Trash). Photos Trash has no undo (restore is not a request). `movies.title` needs the screen to open a title by id (done via `title` param).
- W2 validators: action ids lowercase words joined by `.` and `-`; an undo may not itself have an undo; routes are `app/screen` names.
- Build/test: `cargo test -p commonty-monty-w5`; `cargo clippy -p commonty-monty-w5 --all-targets -- -D warnings`; `nix run .#cargo-nix` after a Cargo change; `python3 .github/api.py --check`. gitleaks was not available in the sessions.

## Waits for a decision
- A Files Trash and sharing places/actions (when the drive lands); a Movies per-title route is a visible change for David to see.
