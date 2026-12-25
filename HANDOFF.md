# Handoff: Monty workstream W1 (core and corner)

**Purpose.** Monty is Commonty's assistant: a corner button and small panel in every app, one assistant with the AI app. Design: `docs/design/monty.md` ("Build plan", W1). David's decisions are in that page and its Open questions: memory on by default and editable; item titles published to Monty by default (Mail too); fine-tuning approved (dev-only tools); per-member corrections and tuning; opt-in share button on busy sessions; organisation admins can switch Monty off or restrict him; weak phones run a small local decision model and may fall back to a box; voice uses the same decisions; the hidden 24 by 52 px tuck arrow.

**Branches and PRs.** #377 `monty-w1`: merged into main (base main, last head `4cf2651b`). `monty-w1-2` (same head, no PR, nothing on it): replaceable, delete it. Nothing unpushed.

**Done and tested.** `core/monty` (`commonty-monty`): decision (codes, grammar, prompt, parse and re-validation, margin check, route rule, persona), W2 registry adapter, routines engine, action gate and ask book, connectors as actions, hand-off bookkeeping, chat store, session, memory (on by default, merged across devices, unreadable file never treated as empty, random ids), corrections, memory pass, face scheduler, org policy, debug view. Tests: `cargo test -p commonty-monty` (about 80, milliseconds), clippy clean. Window side: `app/tauri/src/monty.rs`, `app/web/monty/` (node test `node --test app/web/monty/model.test.mjs`), `app/web/screens/settings/monty.js`. The panel was checked in a real browser with a stub shell. Command lists and `api.txt` updated.

**Not tested.** The tauri crate never built in my environment (no webkit): its glue was tested in a scratch crate only. The conflict-copy listing in `DeviceStore` (names like `name (conflict from device).json`) has never run against real storage. Settings, Monty page never seen in the real app.

**Unfinished (next steps).**
1. No model runs: `session::NoRuntime` answers "no model". Wire the runtime's Generate job (needs a grammar and per-choice probabilities added; `backend.rs` is the stand-in) and call `route.rs` from the AI router.
2. App registry is empty until the apps' manifests (W5 to W9) are wired into `app/tauri/src/monty.rs` (`Registry::default()`).
3. Hide or gate the corner button (`syncMonty` in `app/web/app.js`) until 1 and 2 land: today it appears for every unlocked member and mostly says it cannot help.
4. Not built: Expand into the AI app, the memory Connectors row, profile birthday, hand-off agent loop, per-member tuning tooling, `monty.remember` action.

**Traps.** Never rewrite a file from a failed read (see `persist.rs`). Note ids are 64-bit: send as text to the window. `.github/api.py` must be rerun after public API changes; `nix run .#cargo-nix` after Cargo changes. Never `nix flake check`.

**Waits for David.** Whether the button ships before the model does (item 3).
