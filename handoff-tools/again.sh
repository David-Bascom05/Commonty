S=/tmp/claude-0/s/831631675943/scratchpad; cd /home/user/Commonty
all=$(grep -oE '^ +s\("Player[A-Za-z]+"' app/tauri/src/walk.rs | grep -oE 'Player[A-Za-z]+' | awk '/PlayerBeginsAgain/{exit} {print}' | grep -vE "^(PlayerOpen|PlayerPreparedReopen|PlayerJumpStuck)$" | paste -sd,)
KEEP="MoviesPlay|MoviesFirstPaint" EXTRA="WALK_PLAYER=only" SIZE=1400x900 LIMIT=120 MORE_SKIP=$all bash $S/tools/walkone.sh $S/$1/commonty-app again-$2 PlayerBeginsAgain
grep -B1 -E "JumpStuck|BeginsAgain|PreparedReopen" $S/again-$2.log | cut -c1-500
