# the look's steps up to the spinner, one window: PausedActions kept or left out
S=/tmp/claude-0/s/831631675943/scratchpad; cd $S/bothwt
all=$(grep -oE '^ +s\("Player[A-Za-z]+"' app/tauri/src/walk.rs | grep -oE 'Player[A-Za-z]+' | awk '/PlayerSpinnerLate/{exit} {print}' | grep -vE "^(PlayerOpen${1:+|$1})$" | paste -sd,)
KEEP="MoviesPlay|MoviesFirstPaint" EXTRA="WALK_PLAYER=only" SIZE=1400x900 LIMIT=120 MORE_SKIP=$all bash $S/tools/walkone.sh $S/binboth/commonty-app spin-$2 PlayerSpinnerLate
grep -E "early" $S/spin-$2.log | cut -c1-700
