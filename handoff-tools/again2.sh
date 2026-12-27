# <bin> <name> <regex of steps kept>
S=/tmp/claude-0/s/831631675943/scratchpad; cd /home/user/Commonty
all=$(grep -oE '^ +s\("Player[A-Za-z]+"' app/tauri/src/walk.rs | grep -oE 'Player[A-Za-z]+' | awk '/PlayerDone/{exit} {print}' | grep -vE "^($3)$" | paste -sd,)
KEEP="MoviesPlay|MoviesFirstPaint" EXTRA="WALK_PLAYER=only" SIZE=1400x900 LIMIT=${LIMIT:-200} MORE_SKIP=$all bash $S/tools/walkone.sh $S/$1/commonty-app $2 ${UNTIL:-PlayerBeginsAgain}
grep -B1 -E "^walk: Player" $S/$2.log | cut -c1-420
