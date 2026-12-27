S=/tmp/claude-0/s/347666315134/scratchpad; cd /home/user/Commonty; . $S/env.sh; W=$S/tpr/.github/test-rustc.sh
P=(-p commonty-projects -p commonty-mail -p commonty-network -p commonty-buckets -p commonty-monty -p commonty-accounts -p commonty-accounts-core -p commonty-pages-core -p commonty-feed -p commonty-control-worker -p commonty-decision-eval)
T=(--test extras --test workspace --test threats --test merge --test stack --test speed --test routines --test users_log --test access --test view --test feed --test fleet --test scheduling --test gen)
cargo test --no-run "${P[@]}" "${T[@]}" 2>&1 | grep -E "^error|Finished"
for v in 0 1; do
  for d in  projects mail/seal network buckets monty accounts/client accounts/core pages/core feed control/worker ../tests/monty; do touch core/$d/tests/*.rs 2>/dev/null; done
  w=; [ $v = 0 ] && w=$W; a=$(date +%s%N)
  RUSTC_WRAPPER=$w cargo test --no-run "${P[@]}" "${T[@]}" 2>&1 | grep -E "^error|warning: unused"; b=$(date +%s%N)
  python3 -B .github/test-run.py "${P[@]}" "${T[@]}" > $S/q/both-$v.txt 2>&1; echo "opt $v: exit $?, build $(( (b-a)/1000000 )) ms, run $(( ($(date +%s%N)-b)/1000000 )) ms"
done
