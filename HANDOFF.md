# Handoff: AI agent sessions, box front, SDKs (first pass)

**For:** the first, larger pass at Commonty AI that the newer chat PR (#1076) and `handoff/commonty-ai` replace: a program-facing agent, the box front, the SDKs, the allowance wallet. Read `docs/design/ai.md` (on the branch below). David's wishes: small finished PRs, no new library without him, nothing the app alone can lose, no queue label by an agent, commits authored as David Bascom without attribution lines.

## Branches (all pushed, none has a live PR: #361 and #506 are closed, replaced)
| Branch | Head | Holds |
| --- | --- | --- |
| `claude/commonty-ai-pr-361-xxcyio` | c03b03ace | design doc, `core/ai/{runtime,core}`, the AI app, the loopback endpoint, connector library, box queue, agent loop, SDK clients; main (with batch 4) merged in; layers entries and `behind` threads |
| `claude/commonty-ai-part2-xxcyio` | 2ea2fd26b | all of that plus: box front over the transport (`core/ai/box/src/{serve,engine,front,shape,owner,probe}.rs`), `os/services/ai` (the model process unit and its `ai-unit` check), the allowance wallet and search results (`core/ai/core`), the agent session host, process sandbox, Run/Net/Read/Edit tools (`core/ai/agent`), the `ai` service on the agent socket (`Service::Ai`), `commonty ai models|chat|code`, an asks card in the AI app, Rust/Python/JS SDK clients |
Order: the second contains the first. Neither was merged with batch 5/6; expect conflicts in `app/tauri/src/{lib,commands,walk}.rs`, `Cargo.toml`, `.github/units.py`, and take main's side for anything that is not AI's.

## Done and how tested
`cargo test` and clippy pass for `commonty-ai`, `-box`, `-agent`, `commonty-sdk` and the CLI's tests; the Python and JS SDK tests pass (`python3 -I -m unittest`, `node --test`); Nix `ai`, `ai-unit`, docs links and the CI rule tests (`.github/tests`, layers included) passed on the heads; the walk's AI steps (Home tile, a chat, the asks card, Connectors) pass locally under Xvfb with `WALK_SECTIONS=settings,ai,org` (needs libayatana-appindicator3-1).

## Not tested, not done
- The whole walk on the merged tree and the Nix `app` check on the last heads (a Files test of batch 4 failed on its own, and the full walk times out here on video steps).
- Nothing ran against a real model, GPU, box or provider; the engine and wire are tested with stand-ins.
- Not built: the file-level sandbox (Landlock and a syscall filter: may need a library, ask David), macOS and Windows sandboxes, cloud sessions, context search and embeddings over the socket, model download and sharing, SearXNG box, the controller's probes, voice. Allowance tokens need `voprf` in the users Worker: live infrastructure, for a machine that may touch it.
- Next step where I stopped: merge batch 6 into `part2`, run the walk's AI section and Nix `app`, then cut small PRs from it (the box front and the agent sessions are separable).

## Traps
- A text replace on a Rust file once removed a chunk of `ai.rs` and was pushed before `cargo check`: always check before committing.
- An unreadable saved file must never mean empty (`core/ai/core/src/keep.rs`); copies from two devices merge.
- A pushed commit once failed with "missing necessary objects": a fresh clone plus `git am` pushed it.
- Disk: `cargo clean -p commonty-app` and `nix-collect-garbage` before app builds.

## Commands
`cargo test -p commonty-ai -p commonty-ai-box -p commonty-ai-agent -p commonty-sdk`; `python3 .github/api.py`; `nix run .#cargo-nix`; `nix build .#checks.x86_64-linux.ai`.

## Waits for David
The library question for the file sandbox; whether a program may start agent sessions over the socket at all (the app asks once per program, its asks are answered only in the app window).
