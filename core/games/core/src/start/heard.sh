exec 5>&1 6>&2 7<&0
coproc COMMONTY { exec env --default-signal=INT bash -c "$1" >&5 2>&6 5>&- 6>&- 7<&-; }
P=$COMMONTY_PID
exec 8>&"${COMMONTY[1]}"
trap '' PIPE
read -r _ _ _ _ G _ </proc/$$/stat
playing() {
  local p n
  for p in $(pgrep -r R,S,D,T -g "$G"); do
    read -r n 2>/dev/null </proc/$p/comm || continue
    case "$n" in bash | sh | dash | pgrep | @HELPERS@) ;; *) echo "$p" ;; esac
  done
}
gone=0 stopping=
while :; do
  if IFS= read -r -t 1 line <&7; then
    if [ "$line" = @STOP@ ]; then
      stopping=1
      @END@
    else
      @LINE@
    fi
  elif [ $? -le 128 ]; then
    sleep 1
  fi
  if ! kill -0 "$P" 2>/dev/null; then
    if [ -z "$stopping" ] || [ -z "$(playing)" ]; then break; fi
  elif [ -n "$stopping" ] && [ -z "$(playing)" ]; then
    gone=$((gone + 1))
    if [ $gone -ge 5 ]; then exit 0; fi
  fi
done
wait "$P"
exit $?
