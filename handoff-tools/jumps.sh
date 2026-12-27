#!/usr/bin/env bash
# jumps.sh <bin dir> <name> <args...>: one run at a time, its report in $S/<name>.txt
S=/tmp/claude-0/s/831631675943/scratchpad; b=$1 n=$2; shift 2
exec 9> $S/${LOCK:-jumps}.lock; flock -n 9 || { echo "a run is going"; exit 3; }
rm -rf $S/$n; $S/tools/in.sh "timeout ${MOST:-1500} python3 tests/movies/jumps.py $S/$b/commonty-app $* --keep $S/$n" > $S/$n.txt 2>&1 9>&-
echo "exit $?" >> $S/$n.txt
