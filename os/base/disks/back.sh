# usage: commonty-disk-back <pool>=<device>...
# A data disk unplugged and plugged in again while the box runs, or plugged in
# after it booted without it (docs/design/os.md). For each of the box's own
# data pools whose own disk is there again: a suspended pool is cleared, one
# not imported is imported from that disk alone and unlocked as at boot; then
# it is mounted and the storage services restarted. Nothing is ever formatted,
# forced or looked for on any other disk.
#
# From the unit: UNITS (restarted once a disk is back), KEY_COMMAND (leaves a
# pool's key at /run/commonty/<pool>.key; empty: none), STATE (what is kept
# between runs), and for tests KSTAT, KEYS and WAIT (seconds a clear may take).
STATE=${STATE:-/var/lib/commonty/disk-back}
KSTAT=${KSTAT:-/proc/spl/kstat/zfs}
KEYS=${KEYS:-/run/commonty}
WAIT=${WAIT:-60}
# brought back this often in a day, a disk is left out
MOST=3
mkdir -p "$STATE"

# from the kernel's own record: asking never waits on the disk
state() { cat "$KSTAT/$1/state" 2>/dev/null || echo gone; }

whole() { case $(state "$1") in ONLINE | DEGRADED) return 0 ;; *) return 1 ;; esac; }

note() {
  echo "$1: $2"
  printf '%s: %s\n' "$1" "$2" >"$STATE/$1.note"
}

# how often <pool> was brought back in the last day
times() {
  local now at n=0
  now=$(date +%s)
  [ -e "$STATE/$1.times" ] || {
    echo 0
    return
  }
  while read -r at; do
    [ $((now - at)) -ge 86400 ] || n=$((n + 1))
  done <"$STATE/$1.times"
  echo "$n"
}

# the disk itself, or each of its partitions
parts() { lsblk -nrpo NAME "$(readlink -f "$1")"; }

# a clear of a disk that still will not answer can wait for ever, and nothing
# can stop it: it runs in a unit of its own and is not waited for past WAIT
clear_pool() {
  local pool=$1 i
  systemd-run --quiet --collect --no-block --unit "commonty-disk-clear-$pool" \
    -p TimeoutStopSec=5s zpool clear "$pool" || true
  for ((i = 0; i < WAIT; i++)); do
    whole "$pool" && return 0
    sleep 1
  done
  return 1
}

import_pool() {
  local pool=$1 device=$2 part args=()
  while read -r part; do args+=(-d "$part"); done < <(parts "$device")
  [ ${#args[@]} -gt 0 ] && zpool import -N "${args[@]}" "$pool"
}

unlock_pool() {
  local pool=$1 ok=0
  [ "$(zfs get -H -o value keystatus "$pool/enc")" != available ] || return 0
  [ -n "${KEY_COMMAND:-}" ] && mkdir -p "$KEYS" && "$KEY_COMMAND" "$pool" &&
    zfs load-key -L "file://$KEYS/$pool.key" "$pool/enc" || ok=1
  rm -f "$KEYS/$pool.key"
  return "$ok"
}

mounted() {
  systemctl reset-failed "disks-$1.mount" 2>/dev/null || true
  systemctl start "disks-$1.mount"
}

# <pool> <device>
back() {
  local pool=$1 device=$2 was
  was=$(state "$pool")
  # not there: the report says which pool is missing (os/base/alerts)
  [ -e "$device" ] || return 0
  if whole "$pool"; then
    # imported by an earlier run that could not finish
    if [ "$(zfs get -H -o value keystatus "$pool/enc")" = available ] &&
      systemctl is-active --quiet "disks-$pool.mount"; then
      # it was held up, and something else finished it (the enrolment moves a
      # disk to the box's key): the services still have to open it
      [ ! -e "$STATE/$pool.note" ] || restart=1
      rm -f "$STATE/$pool.note"
      return 0
    fi
  fi
  if [ "$(times "$pool")" -ge "$MOST" ]; then
    note "$pool" "its disk came and went $MOST times in a day: left out. Check its cable, power and health"
    return 0
  fi
  case $was in
    gone)
      import_pool "$pool" "$device" || {
        note "$pool" "a disk is at $device but the pool cannot be imported from it"
        return 0
      }
      ;;
    ONLINE | DEGRADED) ;;
    *)
      clear_pool "$pool" || {
        note "$pool" "its disk is back but ZFS still holds the pool $(state "$pool"): a restart of the box brings it back"
        return 0
      }
      ;;
  esac
  # a return of the disk counts, not another try at one that is here already
  case $was in ONLINE | DEGRADED) ;; *) date +%s >>"$STATE/$pool.times" ;; esac
  unlock_pool "$pool" || {
    note "$pool" "its disk is back but could not be unlocked: trying again later"
    return 0
  }
  mounted "$pool" || {
    note "$pool" "its disk is back but could not be mounted: trying again later"
    return 0
  }
  rm -f "$STATE/$pool.note"
  echo "$pool: back"
  restart=1
}

restart=
for pair in "$@"; do
  back "${pair%%=*}" "${pair#*=}"
done
if [ -n "$restart" ]; then
  # they open their disks as they start: one missing then stays missing
  # shellcheck disable=SC2086 # one unit per word
  systemctl try-restart ${UNITS:-}
fi
