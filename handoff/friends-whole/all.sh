S=/tmp/claude-0/s/459381662839/scratchpad
cp $(ls -t $S/tf/debug/build/commonty-app-people/*/out/commonty_app_people-* | grep -v "\.d$\|\.rlib\|\.rmeta" | head -1) $S/whole/bin
printf '%s\n' ${@:-all_on asked_while_off answered_while_off shown_and_joined_while_off ended_while_off ended_by_one_who_is_then_off} | T=170 xargs -P 3 -I{} bash $S/whole/run.sh $S/whole/bin {}
for t in ${@:-all_on asked_while_off answered_while_off shown_and_joined_while_off ended_while_off ended_by_one_who_is_then_off}; do echo "=== $t"; grep -v "^people:\|^$\|Listening\|RUST_BACK\|^running\|^failures\|^    e2e\|^test " $S/whole/$t.out | cut -c1-700 | tail -14; done
