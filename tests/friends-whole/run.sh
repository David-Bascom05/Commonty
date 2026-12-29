# Each test of app/people/src/e2e/whole.rs on its own made-up clock, all at once: they mostly wait
#   run.sh <the crate's test program>
# from the environment: WHOLE (this folder, with worker.mjs, clock.js and main.js), WORKER (the users Worker's build), WORKERD,
# CLOCK (libfaketime's library for threads)
set -euo pipefail
program=$1
work=$(mktemp -d)
mapfile -t tests < <("$program" --ignored --list e2e::whole:: | sed -n 's/: test$//p')
# a module moved away or renamed is no pass
[ ${#tests[@]} -ge 8 ] || { echo "only ${#tests[@]} whole tests found" >&2; exit 1; }
one() {
  local name=${2##*::} start=$SECONDS
  echo "+0" > "$3/clock-$name"
  if env LD_PRELOAD="$CLOCK" FAKETIME_TIMESTAMP_FILE="$3/clock-$name" FAKETIME_NO_CACHE=1 \
    FAKETIME_DONT_FAKE_MONOTONIC=1 NO_FAKE_STAT=1 timeout 400 "$1" --ignored --exact "$2" --nocapture > "$3/$name" 2>&1 < /dev/null \
    && grep -q "^test result: ok. 1 passed" "$3/$name"; then
    echo "ok: $name ($((SECONDS - start)) s)"
  else
    echo "FAILED: $name ($((SECONDS - start)) s)"; tail -n 60 "$3/$name"; return 1
  fi
}
export -f one
printf '%s\n' "${tests[@]}" | xargs -P 8 -I{} bash -c 'one "$@"' _ "$program" {} "$work"
