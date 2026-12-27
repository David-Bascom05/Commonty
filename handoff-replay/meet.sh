S=/tmp/claude-0/s/131226029589/scratchpad; cd $S; export LD_LIBRARY_PATH=$S/eng:$S/eng/out:$S/eng/ort
sleep 5; until grep -q "^ALL DONE" log/chain28.txt 2>/dev/null; do sleep 3; done
sim=eng/simq/release/sim
( MEMO=memo-a.json timeout 3000 $sim models speech/meet en speech/meet.pace.out; cp speech/meet/memo-a.json speech/meet/memo-b.json; QUIET=1 MEMO=memo-b.json timeout 3000 $sim models speech/meet en speech/meet.quiet.out ) > log/meet.log 2>&1
venv/bin/python - <<'P'
import json; S='/tmp/claude-0/s/131226029589/scratchpad/speech/'
for r in json.load(open(S+'meet.pace.out')): json.dump(r['phrases'],open(f"{S}meet/{r['name']}.phrases",'w'))
P
timeout 1500 eng/simt/release/refs models speech/meet en
venv/bin/python anchor.py meet.pace.out meet.quiet.out
timeout 1500 comet/v/bin/python quality.py meet meet.pace.out meet.quiet.out 2>/dev/null
