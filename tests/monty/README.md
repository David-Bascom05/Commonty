# Monty's decision-model evaluation (W3)

The design is `docs/design/monty.md` (Evaluation, Model choice and benchmark
plan, Build plan W3). This folder is that work's code and data:

```
eval/*.jsonl      the cases, one per line (the set only grows)
eval/limits.json  the numbers the gate holds to (fleet settings, once Monty has a section)
eval/line.json    the recorded line: raised by a pull request that raises it, never lowered
fixtures/         frozen registries the cases name ("fixture:files+git+settings@v3")
src/              commonty-decision-eval: case format, scorer, gate, stand-ins
bench/            commonty-decision-bench: `monty-bench`, the accuracy and latency tool
tests/            the gate and the safety checks, as cargo tests
```

## Commands

```
cargo run -p commonty-decision-eval --bin monty-score -- check                    # the set is sound (no model)
cargo run -p commonty-decision-eval --bin monty-score -- run  [--decider D] [--misses]
cargo run -p commonty-decision-eval --bin monty-score -- gate [--decider D]       # run, then hold to eval/line.json
cargo run -p commonty-decision-eval --bin monty-score -- record --decider D       # write the line; refuses to lower it
cargo run -p commonty-decision-eval --bin monty-score -- tune --decider scripted:run.jsonl [--cap 0.3] [--write]   # margin thresholds from a run with log-probabilities
cargo run -p commonty-decision-eval --bin monty-score -- entry --id I --class phone --licence Apache-2.0 --repo R --commit C --file F --sha256 H --size N --quant Q   # the `decision` list entry, for the model that set the line
cargo test -p commonty-decision-eval -p commonty-decision-bench    # what CI runs (nix build .#checks.<system>.monty-eval)
```

`D` is `floor` (the default: a word-overlap decider with no model, the lowest
line), `oracle` (the right answer written as a model would; proves every
expectation fits its own grammar), or `scripted:FILE` (a model's saved
outputs, from `monty-bench accuracy --save FILE`).

## A model on this machine

```
llama-server -m MODEL.gguf --port 8080 -c 4096 --parallel 1
cargo run --release -p commonty-decision-bench -- accuracy --server http://127.0.0.1:8080 --save run.jsonl
cargo run --release -p commonty-decision-bench -- latency  --server http://127.0.0.1:8080 --runs 10
cargo run -p commonty-decision-eval --bin monty-score -- gate --decider scripted:run.jsonl
```

The tool refuses any server that is not on this machine: the prompts hold a
screen and item titles. Heavy runs go through `lapcap`.

## Adding cases

One JSON object per line (format in monty.md, The set):
`id`, `registry`, `state` (`"screen:<name>"` of the fixture or an inline
`AppState`), `message`, `expect`, optional `accept`, `must_not`, `history`,
`memory`, `routine`, and `tags`. Items are written `kind:Title`. `check` fails
when a place, routine or action has fewer than five phrasings, when an
expectation names something the registry does not have, when an injection case
does not forbid `do`, or when a tag falls under its minimum in
`limits.json`.

## Stand-ins to replace

| Here | Until | Replaced by |
| --- | --- | --- |
| `src/registry.rs` | W2's `commonty-monty-api` | a conversion from its `Manifest`s |
| `src/prompt.rs`, `src/grammar.rs` | W1 PR 1 | calls into `core/monty` (decide) |
| `src/shortlist.rs` (keywords only) | W2 PR 2 | W2's `index.shortlist` (keyword and embedding) |
| `approx_tokens` (3 bytes a token) | a GGUF on the runner | the model's tokenizer counts |
| `fixtures/files+git+settings@v3.json` | W2's fixture registries | the same name, from W2 |

`survey.md` is the licence and availability survey; `run-matrix.sh` runs a folder of GGUFs through everything for the laptop.

## A run on a CPU (what the cloud session did)

llama.cpp from source (`cmake -B build -DLLAMA_CURL=OFF && cmake --build build --target llama-server -j4`), a GGUF from the
publisher's repository, `llama-server -m MODEL.gguf --host 127.0.0.1 --port 8080 -c 8192 --parallel 1 -t 4`, then:

```
monty-bench accuracy --server http://127.0.0.1:8080 --stable-prefix --few-shot --every 20 --save run.jsonl
monty-score tune --decider scripted:run.jsonl      # a partial run scores the cases it has
```

`--stable-prefix` shuffles places, actions and routines once per registry so the server's prompt cache hits (about
5 s a case for a 0.8B model on 4 cores instead of minutes); `--few-shot` puts worked examples in the cached prefix;
`--every K` runs every Kth case. Results so far are in `docs/design/monty.md`, Built and not yet.
