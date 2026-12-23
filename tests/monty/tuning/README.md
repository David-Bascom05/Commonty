# Tuning the decision model (W3, PR 3)

Development-time tools, outside the app and never shipped (David approved,
2026-12-21: LoRA fine-tuning on box GPUs, and a per-member LoRA besides the
few-shot memory). What ships is a GGUF in the signed model list with its hash,
like any model; the recipe lives here. Nothing in this folder runs in CI or in a
cloud session (no GPU): `monty-gen`, `monty-score accept` and the Rust tests do;
the Python is syntax-checked only (`python3 -m py_compile`).

Use it only if the benchmark misses the bar (monty.md, Protocol, 5): the best
two small candidates first, then distilling for the best.

```
 registries ──monty-gen generate──▶ train.jsonl ─┐
 teacher model ──distill_label.py──▶ labelled.jsonl ─monty-gen from-cases─┤
 a member's corrections (cases) ─monty-gen from-cases─▶ member.jsonl ─────┤
                                                                          ▼
                                   train_lora.py (loss on the target only)
                                                │ adapter/
                                   merge_convert.sh ──▶ model.gguf (Q4_K_M, Q8_0)
                                                │
              llama-server + monty-bench accuracy --save ──▶ run.jsonl
                                                │
        monty-score accept --decider scripted:run.jsonl --base scripted:base.jsonl
        (on the Commonty set, and again on the member's set): no worse, or dropped
```

## Rules

- **The evaluation set is never trained on.** `monty-gen generate` drops any
  phrasing within 20% edit distance of an evaluation message (and repeats);
  `from-cases` does the same unless `--keep-eval-overlap`, which only a
  member's own device may pass (their corrections are their own set). A test
  holds this (`tests/gen.rs`). The set used for the final score is kept apart
  from the one used to choose a model.
- **The data is the task as the product asks it:** each example's prompt is the
  one the product builds (shuffled codes, shortlist, screen) and the target the
  exact string the grammar allows.
- **Distilling:** `distill_label.py` asks a large model on a box (a local
  `llama-server`, 127.0.0.1) to write phrasings and decisions for each manifest
  entry; a person checks a sample (`--sample` writes `check.txt`) before
  anything is trained on. Labels that do not resolve against the registry are
  dropped by `monty-gen from-cases`.
- **Per member:** a member's corrections are cases in their space (monty.md,
  Corrections). Their adapter is trained on their strongest device from
  Commonty's data plus their cases, kept sealed, and used only if
  `monty-score accept` passes on both sets: a regression is dropped.
- **Libraries** (a development environment, not the app): torch, transformers,
  peft. See `requirements.txt`. llama.cpp's `convert_hf_to_gguf.py` and
  `llama-quantize` for the GGUF.

## Steps

```
cargo run -p commonty-decision-eval --bin monty-gen -- generate --n 20000 --out train.jsonl
python3 distill_label.py --teacher http://127.0.0.1:8081 --out labelled.cases.jsonl --sample 200
cargo run -p commonty-decision-eval --bin monty-gen -- from-cases labelled.cases.jsonl --out teacher.jsonl
cat train.jsonl teacher.jsonl > all.jsonl
python3 train_lora.py --base Qwen/Qwen3.5-2B --data all.jsonl --out adapter/
./merge_convert.sh Qwen/Qwen3.5-2B adapter/ out/ /path/to/llama.cpp
./accept.sh out/model-Q4_K_M.gguf base-run.jsonl
```
