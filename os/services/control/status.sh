# What this box sees of the services (docs/design/uptime.md). Run as an
# instance it looks at each one in CHECKS ("service=url ..."), from outside and
# signed in to nothing; without internet it writes nothing: it cannot check,
# and says so by not saying. Run as `own`, on every box, it looks at what the
# box itself serves and writes that, with the instance's if there is one, where
# the control agent takes it along with the box's report
dir=${RUNTIME_DIRECTORY:-/run/commonty-status}

# up to TLS only, so a Worker is asked nothing; the website is a file
reach() {
  if [ "$1" = website ]; then
    curl -fsS -m 10 -o /dev/null "$2"
  else
    curl -sS -m 10 --connect-only -o /dev/null "$2"
  fi
}

seen=
add() { # service errors
  seen="$seen${seen:+,}{\"service\":\"$1\",\"errors\":[$2]}"
}
own() { [ -z "$1" ] || printf '{"kind":"own","of":"%s"}' "$1"; }
has() { systemctl cat "$1" >/dev/null 2>&1; }
up() { systemctl is-active -q "$1"; }

# What this box itself serves, each by the check it already has
local_rows() {
  if has commonty-storage.service; then
    # the box's own alert checks (os/base/alerts/report.sh), while fresh
    said=$(find "${CHECKS_FILE:-/run/commonty-checks.json}" -mmin -20 -exec cat {} + 2>/dev/null) || said=
    wrong=
    case $said in *'"name":"storage","ok":false,"stuck":true'*) wrong="boxes-disputed" ;; esac
    case $said in *'"name":"disks","ok":false'*) wrong="check-piece-failed" ;; esac
    up commonty-storage.service || wrong="check-piece-failed"
    for service in files photos movies; do add "$service" "$(own "$wrong")"; done
  fi
  # git's own readiness, where it runs
  if [ -n "${GIT_HEALTH:-}" ] && { up commonty-git.service || systemctl is-failed -q commonty-git.service; }; then
    wrong=
    curl -fsS -m 10 -o /dev/null "$GIT_HEALTH" || wrong="repository-unreachable"
    add git "$(own "$wrong")"
  fi
  if has commonty-compute.service; then
    wrong=
    up commonty-compute.service || wrong="compute-stopped"
    add computers "$(own "$wrong")"
  fi
}

write() { # file
  printf '[%s]\n' "$seen" >"$1.new"
  mv "$1.new" "$1"
}

# the instance's look from outside
look() {
  if ! curl -sS -m 10 --connect-only -o /dev/null "$OUTSIDE"; then
    rm -f "$dir/instance.json"
    return
  fi
  seen=
  for check in $CHECKS; do
    service=${check%%=*}
    errors=
    # once more before it is said
    reach "$service" "${check#*=}" || reach "$service" "${check#*=}" || errors='{"kind":"unreachable"}'
    add "$service" "$errors"
  done
  write "$dir/instance.json"
}

# this box's own services, and what its instance saw while that is fresh
own_look() {
  seen=
  local_rows
  others=$(find "$dir/instance.json" -mmin -15 -exec cat {} + 2>/dev/null) || others=
  others=${others#[}
  others=${others%]}
  seen="$seen${seen:+${others:+,}}$others"
  write "$dir/seen.json"
}

while :; do
  if [ "${1:-}" = own ]; then
    own_look
    pause=120
  else
    : "${OUTSIDE:?}" "${CHECKS:?}"
    look
    pause=300
  fi
  [ -z "${ONCE:-}" ] || break
  sleep "$pause"
done
