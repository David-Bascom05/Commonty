# jt.sh <tag> <rounds> <bins...>: the two jump steps alone, one window at a time, by turns
S=/tmp/claude-0/s/831631675943/scratchpad; echo $$ > $S/jt.pid; tag=$1 n=$2; shift 2
names=$(grep -oE '^ +s\("Player[A-Za-z]+"' /home/user/Commonty/app/tauri/src/walk.rs | grep -oE 'Player[A-Za-z]+' | awk '/PlayerJumpTimes/{exit} {print}' | grep -vE "${NEED:-PlayerOpen|PlayerPlays}" | paste -sd,)
for r in $(seq $n); do for b in $*; do
  KEEP="MoviesPlay|MoviesFirstPaint" EXTRA="WALK_PLAYER=only" SIZE=1400x900 LIMIT=170 MORE_SKIP=$names bash $S/tools/walkone.sh $S/$b/commonty-app jt/$tag-$b-$r PlayerJumpSeen; done; done; touch $S/jt/$tag.done
