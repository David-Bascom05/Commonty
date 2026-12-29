proton() { if [ "$1" = run ]; then shift; fi; wine "$@"; }
xvfb-run() {
  while :; do
    case "$1" in
      -s | -n | -e | -f | -w | -p) shift 2 ;;
      -*) shift ;;
      *) break ;;
    esac
  done
  if [ "$DISPLAY" = :99 ]; then "$@"; return; fi
  Xvfb :98 -screen 0 1024x768x24 -nolisten tcp >/dev/null 2>&1 &
  local x=$! r
  sleep 1
  DISPLAY=:98 "$@"
  r=$?
  kill $x 2>/dev/null
  return $r
}
nc() { (exec 3<>"/dev/tcp/${*: -2:1}/${*: -1}") 2>/dev/null; }
telnet() { rcon -t telnet -a "${*: -2:1}:${*: -1}"; }
