# Decision-model survey (W3, PR 2)

Licences and GGUF availability, checked 2026-12-22 from public model cards
through a web search. The cloud session cannot download or run a model, so this
is a licence and availability survey only; no accuracy or speed is claimed.
Re-check the licence file of the exact repository at download time, and record
the hash in the model list entry. Community GGUF repackagers restate the
upstream licence and sometimes get it wrong (one Granite 4 Micro build was
found labelled CC BY-NC 4.0 against IBM's Apache-2.0): only the publisher's own
repository counts.

| Model | Licence | GGUF | Status |
| --- | --- | --- | --- |
| Qwen3.5 2B | Apache-2.0 (Qwen's model card) | yes, several (Unsloth, LM Studio) | candidate: phone, CPU, helper |
| Qwen3.5 4B | Apache-2.0 (restated by GGUF repositories) | yes (Unsloth) | candidate: GPU computers |
| Qwen3.5 8B | not found by the search | not found | confirm it exists before the run; else use the nearest size |
| Qwen3 1.7B / 4B / 8B | Apache-2.0 | yes | baseline family |
| Granite 4.0 Micro (3B) | Apache-2.0 (IBM's announcement, Hugging Face card) | yes (Unsloth) | candidate; built for tool calling |
| Granite 4.0 Tiny | Apache-2.0 (same announcement) | to check | candidate |
| Phi-4-mini (3.8B) | MIT (Microsoft's card, to verify) | to check | candidate |
| SmolLM3 3B | Apache-2.0 (Hugging Face's card, to verify) | to check | candidate |
| Ministral 3B / 8B | licence per version | to check | leave out unless the version is Apache-2.0 or MIT |
| gpt-oss-20b | Apache-2.0 | yes | boxes and big GPUs only: the upper bound |
| a 0.5 to 1B model | to check | to check | only to see where accuracy falls off |

Left out whatever its score: any non-commercial or use-restricted licence
(monty.md, Candidates). Gemma and Llama are out by the decision of ai.md and
dictation.md.

## Running it

`run-matrix.sh` runs every GGUF in a folder through the accuracy run (with and
without the grammar) and the latency harness, and writes one results folder per
model. It starts `llama-server` on 127.0.0.1 and stops it by its exact PID.
Heavy runs go through `lapcap` on the laptop; the phone is run by hand
(README, a model on this machine) with its server forwarded to 127.0.0.1.

Then, per model: `monty-score tune --decider scripted:<run>.jsonl --write`
for the margin thresholds (written beside the line as `eval/thresholds.json`),
and `monty-score record --decider scripted:<run>.jsonl` for the line, in the
pull request that records the model choice. The choice rule is monty.md,
Protocol, 5.
