# Handoff: Monty W9 (Settings, Backups, Network, Devices, Computers, Games, Home)

**State: all my work is merged into main; nothing unpushed.** Designs: `docs/design/monty.md` (W9 in the Build plan, and "Built and not yet" for W9).

## What it is for
The seven apps tell Monty (the assistant) where things are and what he may do: places, controls, actions, routines, and what their screens share. David's decisions that shape it: account actions are places only ("go to Devices", never an action); apps share only what their state schema lists; nothing is sent anywhere for a bug report.

## Branches and PRs (all landed through `monty-all`)
- #373 `monty-w9`, head `4a9cb4b6`, base main: merged (the merge commit is the head of #418, `adcb4e76`).
- #418 `monty-w9-2`, base `monty-w9`: closed, its content is in main.
- #421 `monty-w9-3`, head `6f14fd54`, base `monty-w9-2`: closed, its content is in main.

## What is there and how it was tested
- `core/monty/w9` (crate `commonty-monty-w9`): seven manifests on `commonty-monty-api`, `phrases.rs` (five phrasings per id), `eval/w9.jsonl` (145 cases written from them; a test holds them equal), `settings_tab`, `window_screen`, state for Settings and Home (page and apps off only).
- Window: `app/web/screens/monty-w9.js` (place table, `monty-go` handler, state hook), `data-monty` marks, `screens/settings/about.js` (What's new, Report a bug), `app/web/whatsnew.txt`.
- Tests: `cargo test -p commonty-monty-w9` (13 tests: W2's contract kit, window table equals manifests, controls marked, whats-new names the app version); `node --test app/web/screens/monty-w9.test.mjs app/web/screens/settings/about-text.test.mjs`; `python3 .github/api.py --check`. Nix: `monty-w9` and `monty-w9-ui` in `tests/default.nix`. Not tested: anything in the running app or a browser; the routines against the live panel.

## Unfinished
- `settings.app-switch` is published but cannot run: its request `settings.setApp` is not in agent.md or the agent edge. Needs David's decision (a program-facing request), then the agent proxy side.
- `eval/w9.jsonl` uses registry `manifests:w9` and screens `screen:settings` / `screen:home` that W3's scorer does not have; `settings.app-switch` and `computers.reach` have phrasings but no cases (typed arguments).
- `whatsnew.txt` is placeholder text; fill it at each release (a test checks its first line is the app version).
- Run the four routines (connect a box, add a device, Apps tour, status) against the live panel and fix descriptions the evaluation finds.

## Traps
- A route is lowercase words; the window's screens are camelCase (`window_screen` maps). Settings is one screen with tabs (`settings_tab`).
- Place tables are looked up with `Object.hasOwn`; a plain lookup matched `__proto__`.
- Under Nix the window's files reach the Rust tests as `COMMONTY_WINDOW`.
