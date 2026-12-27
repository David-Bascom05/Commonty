S=/tmp/claude-0/s/831631675943/scratchpad
while pgrep -f "^bash $S/tools/builds.sh" >/dev/null; do sleep 3; done
RUNS="f1" bash $S/tools/ui.sh; echo walk done
