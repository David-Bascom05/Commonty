#!/usr/bin/env bash
# By hand: a tuned adapter's acceptance on the laptop (tests/monty/tuning)
# Run a tuned GGUF through the set and take it only if it is no worse than the
# base on the Commonty set (and, for a member's adapter, on theirs: pass their
# cases folder as the third argument, laid out like tests/monty).
#   accept.sh TUNED.gguf BASE_RUN.jsonl [MEMBER_ROOT BASE_MEMBER_RUN.jsonl]
set -euo pipefail
gguf=${1:?tuned gguf}
base=${2:?base run}
port=${MONTY_PORT:-8080}
here=$(cd "$(dirname "$0")/.." && pwd)
score="cargo run -q --release -p commonty-decision-eval --bin monty-score --"
bench="cargo run -q --release -p commonty-decision-bench --"
llama-server -m "$gguf" --host 127.0.0.1 --port "$port" -c 4096 --parallel 1 >/dev/null 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
for _ in $(seq 1 120); do curl -fsS "http://127.0.0.1:$port/health" >/dev/null 2>&1 && break; sleep 1; done
$bench accuracy --server "http://127.0.0.1:$port" --save tuned-run.jsonl >/dev/null
$score accept --decider scripted:tuned-run.jsonl --base "scripted:$base"
if [ -n "${3:-}" ]; then
  $bench accuracy --root "$3" --server "http://127.0.0.1:$port" --save tuned-member-run.jsonl >/dev/null
  $score accept --root "$3" --decider scripted:tuned-member-run.jsonl --base "scripted:${4:?base member run}"
fi
echo "accepted"
