# Handoff: Commonty AI

**For:** AI in the app: chat with a model on this computer, with a provider key, or on the person's own box; then Monty answering in his panel. Design: `docs/design/ai.md`, `docs/design/monty.md`.

**David's wishes:** small finished PRs, first version soon. AI is always on Home and turned on inside the app. The box part is for a person's own boxes only, with gpt-oss-20b or a better fitting open model (box of 24 threads, 33 GB); a box's own services and members' computers come first, so the model is loaded only while asked and let go after minutes. Speed is measured, not estimated. **Monty's panel is what he waits for most.** Take sensible defaults and say so. One model runtime for AI and Dictation (branch `dictation-joined`, another agent's: read, do not push).

## Branches and PRs, in landing order
| | Head | Base | State |
| --- | --- | --- | --- |
| #1076 `claude/commonty-ai-chat` | d33bbc2eb | main | ready; the seven mends of the second look are in, to be read again |
| no PR, `claude/commonty-ai-box` | 0d6d30290 | stacked on 2fdbbcf46, an older head of #1076 | WIP |
| #673 `ai-next` (base `ai-part1`) | 9139d4983 | old | draft; keep until its pieces are replaced: box front, agent, SDK, allowance, rules, voice, connectors, data search |
| #909, #672 | | | closed, replaced by #1076 |

## Done and tested
- **#1076:** see its text. Each mend has a test that fails on the code before it (`app/ai/tests/{locks,look,plain}.rs`, `core/ai/core/src/provider.rs`, `tests/web/ai_key.test.mjs`).
  Point 7 differs from the order asked: storage is cleared first and the waiting files after it, but storage is held for both, so no upload comes between, and a crash halfway is done again.
- **Not run on its last head:** the Nix `ai` check with main's new `core/rust.nix` (it evaluates; the conflict there was resolved by hand), the walk since the mends, the app's whole Nix check, VM tests, the Linux packages, a real graphics card.
- **Box:** `core/ai/box`, `core/storage/net/src/ai.rs`, `os/services/ai`, `app/ai/src/boxes.rs`. Its crates' tests and the rule tests pass, the Nix `ai` check built one commit before its head. Measured through the packaged service with gpt-oss-20b on 4 cores at 2.1 GHz, no card: 4.8 to 6.0 words a second, first word 15 s with loading and 1 s after, 13.9 GB of memory. Never run on a real box.

## Unfinished, next steps
1. Box: the walk stopped at `AiBoxReady` on an old selector, mended in the last commit and not walked again. Put the two commits on #1076's newest head (or main once it landed); expect small conflicts in `app/ai/src/lib.rs`. Walk "ai", drop "WIP", open its PR.
2. Monty's panel: not begun. `core/monty` is complete but its `backend::Generate` is a stand-in: it needs a runtime job with a grammar and a probability per choice. Glue: `app/tauri/src/monty.rs`; page: `app/web/monty/`. His look and scenes stay as they are. Own small PR.

## Traps
- A lock test that fails 1 time in 30 is a real race: the last one was an engine left running. Anything that uses the engine takes a `Worker::turn()` first, which a lock ends.
- `c-row` takes `onaction` only as a property set after it is made. Screens use the kit's parts only (`.github/tests/test_web.py`); a new test file is listed in `test_checks_run.py`.
- A file already sent still counts in `saves().waiting()` until the boxes have it.
- Run `.github/tests` as a user who is not root and without a GitHub token; two tests (`test_cache`, `test_vm_plan`) need cargo and nix to be readable by that user.

## Commands
`cargo test -p commonty-app-ai -p commonty-ai -p commonty-ai-device -p commonty-ai-box`; `cargo test -p commonty-app every_command_answers`; `node --test tests/web/*.test.mjs`; `nix build .#checks.x86_64-linux.ai`; after a dependency or public item changes: `nix run .#cargo-nix` and `python3 .github/api.py`.

## Waits for David or a second look
- #1076: the mends read again, then landing.
- A real box run needs from David: an OS release with the service on the box, the box claimed to his account, about 32 GB of free disk and 14 GB of free memory, then picking the model in AI's settings.
- Defaults taken: 5 minutes idle on a box (10 on a device), one answer at a time with 8 waiting, 20 GB of disk kept free; a chat with nothing chosen stays on a device that has a model.
- The commit 87105074c, which must be in no branch, was not in the clone used: git could not answer, so check it where it exists.
