# hand2.sh <bin dir> <out> [cases]
S=${S:?a scratch folder}; . $S/env.sh; b=$1; o=$2; shift 2; cd $S/$b/t; rm -rf $S/$o
python3 jumps.py $S/$b/commonty-app "$@" --hand --jumps ${JUMPS:-201} --jobs ${JOBS:-3} --limit ${LIMIT:-1500} --keep $S/$o > $S/$o.txt 2>&1; echo "exit $?" >> $S/$o.txt; cut -c1-260 $S/$o.txt
