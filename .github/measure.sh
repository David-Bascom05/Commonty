#!/usr/bin/env bash
# the suite, some tests alone and under load, every result kept
set -uo pipefail
bad=0
T=a_person_beside_a_sync
t() { COMMONTY_CLI=$PWD/target/debug/commonty cargo test -q -p commonty -p commonty-app-device --lib -- "$@" 2>&1; }
flushes() {
  python3 - <<'P'
import fcntl, os, sys, tempfile, time
d = tempfile.mkdtemp(); took = []
for i in range(30):
    f = os.open(f"{d}/{i}", os.O_WRONLY | os.O_CREAT); os.write(f, b"x" * 4096)
    a = time.time()
    fcntl.fcntl(f, fcntl.F_FULLFSYNC) if sys.platform == "darwin" else os.fsync(f)
    took.append(1000 * (time.time() - a)); os.close(f)
took.sort(); print("FLUSH ms: median %.1f, longest %.1f" % (took[15], took[-1]))
P
}
echo "== alone"; flushes
for i in 1 2 3; do echo "-- $i"; t $T --nocapture --test-threads=1 | grep -E "STEP|aged|held for|waited|test result|panicked|took" ; [ "${PIPESTATUS[0]}" = 0 ] || bad=1; done
for i in 1 2 3; do echo "== whole suite $i"; t > out.txt || bad=1; grep -E "test result|panicked|FAILED|STEP|aged" out.txt; done
echo "== under load"
pids=()
for _ in $(seq "$(getconf _NPROCESSORS_ONLN)"); do (while :; do :; done) & pids+=($!); done
(while :; do dd if=/dev/zero of=load.bin bs=1048576 count=200 2>/dev/null; sync; done) & pids+=($!)
flushes
for i in 1 2 3 4 5; do echo "== whole suite under load $i"; t > out.txt || bad=1; grep -E "test result|panicked|FAILED|STEP|aged" out.txt; done
kill "${pids[@]}"
exit $bad
