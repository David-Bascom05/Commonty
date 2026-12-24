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
# between runs), and for tests KSTAT, KEYS, WAIT (seconds a step on a doubtful
# disk may take) and SETTLE (seconds it must then stay up).
STATE=${STATE:-/var/lib/commonty/disk-back}
KSTAT=${KSTAT:-/proc/spl/kstat/zfs}
KEYS=${KEYS:-/run/commonty}
WAIT=${WAIT:-60}
SETTLE=${SETTLE:-10}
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

# a command on a disk that does not answer can wait for ever, and nothing can
# stop it: it runs in a unit of its own, and is not waited for past WAIT
# <unit> <done: a command that says it happened> <command>...
apart() {
  local unit=$1 done=$2 i
  shift 2
  systemd-run --quiet --collect --no-block --unit "$unit" -p TimeoutStopSec=5s "$@" || true
  for ((i = 0; i < WAIT; i++)); do
    $done && return 0
    sleep 1
  done
  return 1
}

clear_pool() {
  local pool=$1
  echo "$pool: suspended and its disk there: clearing"
  apart "commonty-disk-clear-$pool" "whole $pool" zpool clear "$pool"
}

# ZFS calls a pool whole again before it has asked the disk anything: a dead
# one is found by having it written to
answers() {
  local pool=$1 ok=$STATE/$1.answers
  rm -f "$ok"
  # shellcheck disable=SC2016 # for the unit's own shell
  apart "commonty-disk-probe-$pool" "test -e $ok" \
    "$BASH" -c '"$1" sync "$2" && : >"$3"' probe "$(command -v zpool)" "$pool" "$ok" || return 1
  sleep "$SETTLE"
  whole "$pool"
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
  answers "$pool" || {
    note "$pool" "its disk is there but does not answer: a restart of the box brings it back, if the disk is sound"
    return 0
  }
  unlock_pool "$pool" || {
    note "$pool" "its disk is back but could not be unlocked: trying again later"
    return 0
  }
  mounted "$pool" || {
    note "$pool" "its disk is back but could not be mounted: trying again later"
    return 0
  }
  rm -f "$STATE/$pool.note"
  # every block read against its checksum: what a write cut off by the unplug
  # left behind is found, and ZFS drops the errors it has mended. Apart, and not
  # waited for: pulled again here, the disk would hold this run for ever
  systemd-run --quiet --collect --no-block --unit "commonty-disk-scrub-$pool" \
    -p TimeoutStopSec=5s zpool scrub "$pool" || true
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
