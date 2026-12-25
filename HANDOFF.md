# Handoff: Monty decision-model evaluation (workstream W3)

## What it is for
Monty's decision model reads each message and picks one of six decisions (say, go, run, do, hand, ctl) from a closed list built from what the apps publish (`docs/design/monty.md`, Evaluation and Model choice). W3 builds what measures it and tunes it: the case set, the scorer, the CI gate, the benchmark tool, margin thresholds, the data and LoRA recipe. Owner's decisions that apply: the shortlist is automatic and never shown; a model may write item descriptions on any allowed route; fine-tuning (LoRA on box GPUs, dev-only tools outside the app) is approved, and so is a per-member LoRA next to few-shot corrections; weak phones run a small decision model locally and may fall back to a box; voice uses the same decisions; organisation admins can restrict Monty per service (a service that is off is not in the lists, see `api_bridge.rs`); no new libraries without asking.

## Branches and PRs (all merged into main; nothing unpushed)
| PR | Branch | Head | State |
| --- | --- | --- | --- |
| 380 | monty-w3 | 409baee93a | merged: set, scorer, gate, `monty-bench`, nix check |
| 396 | monty-w3-pick | db43cbb7a4 | merged: margin tuner, survey, run matrix |
| 400 | monty-w3-tune | ac5d5570d1 | merged: data recipe, `accept`, tuning scripts |
| 424 | monty-w3-api | dd7ed11c54 | closed, its commits are in main (W2 bridge, voice cases, list entry) |
| 432 | monty-w3-run | 4ab20ed6b9 | closed, in main (real-server fixes, `--few-shot`, `--stable-prefix`) |
| - | wip-monty-w3-margin | - | replaced by 396 |

## Done and tested
`tests/monty` (crates `commonty-decision-eval`, `commonty-decision-bench`): about 2,000 cases, scorer, gate (1 point overall, 3 per tag, no rise in wrong-action rate, token budgets, cases never removed), grammar and prompt stand-ins with a small GBNF matcher, `monty-score check|run|gate|record|tune|accept|entry`, `monty-bench accuracy|latency`, `monty-gen`, `tuning/` scripts. Tested by `cargo test -p commonty-decision-eval -p commonty-decision-bench`, clippy, and the nix check `monty-eval`. The harness was also run against a real llama-server on CPU.

First real runs (CPU, stock models, partial samples, raw-completion prompt): Qwen3.5-0.8B 7% decision exact; 2B 3% without examples, 31% with worked examples; 4B 74%, then 81% (wrong-action 5%) with examples incl. a quoted-text and a closed-choice action, on 62 cases. Bar: 95% exact, 0.3% wrong-action. Margin tuner finds no thresholds that help: the wrong decisions are confident. Raw run files were in a session scratch folder and are lost; re-run.

## Unfinished (needs a GPU or the laptop)
Full-set runs (`tests/monty/run-matrix.sh`) of every candidate in `tests/monty/survey.md`, phone class over adb; choose a model per device class; record the real line and thresholds (`monty-score record`, `tune --write`, `entry`); first real LoRA fine-tune with the examples in the prompt (`tuning/*.py` never trained anything; Python is only syntax-checked); the `decision` model list entries. Next step: build llama.cpp, `monty-bench accuracy --server ... --stable-prefix --few-shot --save run.jsonl`.

## Traps and faults
- llama.cpp grammar rule names are letters, digits, dashes only; escapes `\xNN \uNNNN \UNNNNNNNN`. Probabilities need `post_sampling_probs` (done).
- Per-message code shuffling defeats the prompt cache; `--stable-prefix` shuffles lists once per registry. A saved run remembers which table it used.
- The recorded line is the floor (a word-overlap decider with no model); it falls when the set gains cases needing text arguments, so re-record it (delete `eval/line.json`, `record`) and say why. A model's line must never be lowered.
- Each `api.txt` must be current (`python3 .github/api.py --check`). `nix run .#cargo-nix` after Cargo changes.
- CPU speed: about 5 s a case for 0.8B, 25 s for 4B (4 cores, prefix cached).

## Waits for a decision
W1: whether the product prompt carries worked examples and whether the code shuffle is per registry or per message. Owner: the model choice per class once measured.
