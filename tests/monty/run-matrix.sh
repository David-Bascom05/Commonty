#!/usr/bin/env bash
# By hand: the model survey on the laptop: GGUFs and a GPU (tests/monty/README.md)
# Every GGUF in a folder through monty-bench, results under OUT/<model>/.
#   tests/monty/run-matrix.sh MODELS_DIR OUT_DIR [extra llama-server flags]
# Needs llama-server on PATH and a built monty-bench. Run it through lapcap on
# the laptop; the cloud sessions do not run models (docs/design/monty.md).
set -euo pipefail
models=${1:?models dir}
out=${2:?output dir}
shift 2
port=${MONTY_PORT:-8080}
bench=${MONTY_BENCH:-cargo run -q --release -p commonty-decision-bench --}
mkdir -p "$out"
for gguf in "$models"/*.gguf; do
  name=$(basename "$gguf" .gguf)
  dir="$out/$name"
  mkdir -p "$dir"
  llama-server -m "$gguf" --host 127.0.0.1 --port "$port" -c 4096 --parallel 1 "$@" >"$dir/server.log" 2>&1 &
  pid=$!
  up=0
  for _ in $(seq 1 120); do
    if curl -fsS "http://127.0.0.1:$port/health" >/dev/null 2>&1; then up=1; break; fi
    kill -0 "$pid" 2>/dev/null || break
    sleep 1
  done
  if [ "$up" = 1 ]; then
    $bench accuracy --server "http://127.0.0.1:$port" --save "$dir/run.jsonl" >"$dir/accuracy.txt" || echo "accuracy failed" >>"$dir/errors.txt"
    $bench accuracy --server "http://127.0.0.1:$port" --no-grammar --save "$dir/run-no-grammar.jsonl" >"$dir/accuracy-no-grammar.txt" || echo "no-grammar run failed" >>"$dir/errors.txt"
    $bench latency --server "http://127.0.0.1:$port" >"$dir/latency.txt" || echo "latency failed" >>"$dir/errors.txt"
  else
    echo "server did not start" >"$dir/errors.txt"
  fi
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
done
