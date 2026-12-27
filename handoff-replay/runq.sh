S=/tmp/claude-0/s/131226029589/scratchpad; cd $S; export LD_LIBRARY_PATH=$S/eng:$S/eng/out:$S/eng/ort QUIET=1 MEMO=memo-q.json
until grep -q "^ALL DONE" log/chain27.txt 2>/dev/null; do sleep 2; done
for d in "en zh" "zh en"; do set -- $d; cp speech/$1/memo2.json speech/$1/memo-q.json; timeout 3000 eng/simq/release/sim models speech/$1 $2 speech/$1.quiet.out > log/runq-$1.log 2>&1 & done; wait
tail -qn1 log/runq-*.log; venv/bin/python score.py en:en.pace.out en:en.quiet.out zh:zh.pace.out zh:zh.quiet.out
for d in en zh; do timeout 1500 comet/v/bin/python quality.py $d $d.pace.out $d.quiet.out 2>/dev/null; done
