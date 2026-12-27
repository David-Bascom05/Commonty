S=/tmp/claude-0/s/459381662839/scratchpad; export WHOLE=$S/whole ADMIN="ssh-ed25519 AAAA x" OUTSIDE=$S/whole/o/try
(sleep 7) | LD_PRELOAD=/usr/lib/x86_64-linux-gnu/faketime/libfaketimeMT.so.1 FAKETIME_TIMESTAMP_FILE=$S/whole/clock-try FAKETIME_NO_CACHE=1 FAKETIME_DONT_FAKE_MONOTONIC=1 timeout 20 node $S/whole/worker.mjs > $S/whole/try.url 2>$S/whole/try.err &
for i in 1 2 3 4 5 6; do [ -s $S/whole/try.url ] && break; sleep 1; done; U=$(cat $S/whole/try.url); echo "url $U"
curl -s --noproxy '*' -m 5 $U/v1/stamp/key; echo; echo "+17280000" > $S/whole/clock-try; curl -s --noproxy '*' -m 5 "$U/v1/stamp/key?"; echo; head -c 900 $S/whole/try.err
