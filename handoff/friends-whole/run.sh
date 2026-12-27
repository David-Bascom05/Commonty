# one test of whole.rs, on its own made-up clock:  run.sh <binary> <test>
S=/tmp/claude-0/s/459381662839/scratchpad; f=$S/whole/clock-$2; echo "+0" > $f
cd /tmp/claude-0/s/459381662839/scratchpad/fu/app/people
export NO_PROXY="$NO_PROXY,.commonty.org,commonty.org" no_proxy="$no_proxy,.commonty.org,commonty.org" CARGO_MANIFEST_DIR=$PWD WHOLE=$S/whole
LD_PRELOAD=/usr/lib/x86_64-linux-gnu/faketime/libfaketimeMT.so.1 FAKETIME_TIMESTAMP_FILE=$f FAKETIME_NO_CACHE=1 FAKETIME_DONT_FAKE_MONOTONIC=1 NO_FAKE_STAT=1 \
  timeout ${T:-240} $1 --exact e2e::whole::$2 --nocapture > $S/whole/$2.out 2>&1; echo "$2 exit=$? $(grep -c '^ok:' $S/whole/$2.out) steps ok"
