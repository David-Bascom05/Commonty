# One report: each thing looked at, whether it is well, and if not what to do.
# Signed with the key the box asks the unlock service with. A box that is not
# enrolled yet, or cannot reach the service, ends quietly: silence is noticed
# from the other end.
#
# From the wrapper: BOX, ALERTS, PCR_BANK; TUNNEL_READY where the box has a
# tunnel, STORAGE=1 where it keeps the owner's files, STORAGE_ALONE=1 where its
# settings name no other box storing with it, STORAGE_PEERS the program that
# lists the storing boxes the storage Worker signed (asked when
# STORAGE_ALONE=1), RESTARTS (how many in an hour is "keeps
# restarting"), STORAGE_BOX (the storage program, asked what it serves),
# MOVIES=1, COMPUTE=1 where the box runs those, SHED (a file: each service that may be shed, and what covers
# it while it is down).
dir=/boot/commonty/unlock
[ -e "$dir/enrolled" ] || exit 0

check() {
  jq -cn --arg name "$1" --argjson ok "$2" --arg detail "${3:-}" '{name: $name, ok: $ok, detail: $detail}'
}

# Units that restarted by themselves at least RESTARTS times in the last hour.
# The counts are kept between reports, an hour of them.
restarting() {
  local kept=/var/lib/commonty-report/restarts now units
  now=$(date +%s)
  units=$(systemctl list-units --type=service --all --plain --no-legend | awk '{print $1}')
  touch "$kept"
  if [ -n "$units" ]; then
    # shellcheck disable=SC2086
    systemctl show -p Id -p NRestarts $units |
      awk -v now="$now" 'BEGIN {RS = ""; FS = "\n"} {
        id = ""; n = ""
        for (i = 1; i <= NF; i++) {
          split($i, kv, "=")
          if (kv[1] == "Id") id = kv[2]
          if (kv[1] == "NRestarts") n = kv[2]
        }
        if (id != "" && n != "") print now, id, n
      }' >>"$kept"
  fi
  awk -v since="$((now - 3600))" '$1 >= since' "$kept" >"$kept.new"
  mv "$kept.new" "$kept"
  awk -v now="$now" -v most="$RESTARTS" '
    !($2 in first) {first[$2] = $3}
    $1 == now {last[$2] = $3}
    END {for (u in last) if (last[u] - first[u] >= most) printf "%s ", u}' "$kept"
}

# Whether this box is the only one storing: it has no peers in its own
# settings, and the storage Worker names no other box in entries signed with
# its key (STORAGE_PEERS, `commonty-storage-box peers`, checks each). Anything
# that cannot be checked counts as alone: the alert stays rather than hides
alone() {
  local names
  [ "${STORAGE_ALONE:-}" = 1 ] || return 1
  [ -n "${STORAGE_PEERS:-}" ] || return 0
  names=$("$STORAGE_PEERS" peers 2>/dev/null) || return 0
  [ -n "$names" ] || return 0
  ! grep -qvxF -- "$BOX" <<<"$names"
}

# The piece server's last repair round: stripes that cannot be rebuilt until
# boxes return, and missing pieces with nowhere to go
storage() {
  local line stuck room
  line=$(journalctl -u commonty-storage.service -o cat --since -1h | grep '^repair: ' | tail -n1) || true
  stuck=$(sed -n 's/.* stuck \([0-9]*\).*/\1/p' <<<"$line")
  room=$(sed -n 's/.* no room \([0-9]*\).*/\1/p' <<<"$line")
  local wrong=
  # never well while it is the only copy: the open check is mailed again each day
  if alone; then
    wrong+="ONE COPY ONLY: $BOX is the only box storing, no redundancy; losing it or its disk loses the files. "
  fi
  [ "${stuck:-0}" = 0 ] || wrong+="$stuck stripe(s) cannot be rebuilt until boxes return; "
  [ "${room:-0}" = 0 ] || wrong+="$room missing piece(s) have nowhere to go: too few boxes, homes or room; "
  if [ -z "$wrong" ]; then check storage true; else check storage false "$wrong"; fi
}

# Services left down after failing again and again: how often, how many of
# those were kills for memory, and what does their job meanwhile
shed() {
  local u log n oom
  for u in $1; do
    log=$(journalctl -u "$u" -o cat --since -1h)
    n=$(grep -c "Failed with result" <<<"$log" || true)
    oom=$(grep -c "Failed with result 'oom-kill'" <<<"$log" || true)
    printf '%s is down: it failed %s times in the last hour (%s killed for memory); the box runs without it and tries it again hourly. Meanwhile %s. ' \
      "$u" "$n" "$oom" "$(jq -r --arg u "$u" '.[$u]' "$SHED")"
  done
}

# The first hour after a boot the last one did not end cleanly
# (os/base/system/watchdog.nix)
restart() {
  local why at boot
  read -r why at boot </var/lib/commonty/watchdog/last 2>/dev/null || true
  if [ "${boot:-}" != "$(cat /proc/sys/kernel/random/boot_id)" ] || [ "$(cut -d. -f1 /proc/uptime)" -ge 3600 ]; then
    check restart true
  elif [ "$why" = crashed ]; then
    check restart false "restarted at $(date -u -d "@$at" '+%F %T') UTC after the kernel crashed: $(cat /var/lib/commonty/watchdog/crash 2>/dev/null) (its log: /var/lib/commonty/watchdog/crash.log)"
  elif [ "$why" = watchdog ]; then
    local crashed
    crashed=$(cat /var/lib/commonty/watchdog/crash 2>/dev/null || true)
    check restart false "restarted by the watchdog at $(date -u -d "@$at" '+%F %T') UTC: it had hung${crashed:+, after the kernel crashed: $crashed (its log: /var/lib/commonty/watchdog/crash.log)}"
  elif [ "$why" = unclean ]; then
    check restart false "restarted at $(date -u -d "@$at" '+%F %T') UTC without shutting down: a power cut, crash or hang"
  else
    check restart true
  fi
}

# What this box says of the services it runs (docs/design/uptime.md): the
# storage server's own check of itself, and whether the computers' service
# runs. A storing box with nothing fresh from its server says its check failed
serving() {
  local said='{"serving":[],"reached":[]}' services='["files","photos","network"]' computers
  [ "${MOVIES:-}" != 1 ] || services='["files","photos","movies","network"]'
  if [ "${STORAGE:-}" = 1 ]; then
    if ! said=$("$STORAGE_BOX" serving 2>/dev/null) || [ -z "$said" ]; then
      said=$(jq -cn --argjson s "$services" '{serving: [$s[] | {service: ., errors:
        (if . == "network" then [] else [{kind: "own", of: "check-piece-failed"}] end)}], reached: []}')
    fi
    said=$(jq -c --argjson s "$services" '.serving |= map(select(.service as $n | $s | index($n)))' <<<"$said")
  fi
  # with no key of the controller's set, the box has no computers' service
  if [ "${COMPUTE:-}" = 1 ] && systemctl cat commonty-compute.service >/dev/null 2>&1; then
    computers='[]'
    systemctl is-active --quiet commonty-compute.service || computers='[{"kind":"own","of":"compute-stopped"}]'
    said=$(jq -c --argjson e "$computers" '.serving += [{service: "computers", errors: $e}]' <<<"$said")
  fi
  jq -c '{name: "serving", ok: true, detail: ""} + .' <<<"$said"
}

checks() {
  local missing=
  for pool in $POOLS; do
    zpool list "$pool" >/dev/null 2>&1 || missing+="$pool "
  done
  if [ -n "$missing" ]; then
    check disks false "pool(s) not here, the disk failed or is gone: $missing(the box runs without them; storage repairs their pieces elsewhere)"
  elif [ "$(zpool status -x 2>&1)" = "all pools are healthy" ]; then
    check disks true
  else
    check disks false "a ZFS pool is not healthy: zpool status -x"
  fi

  local full level
  for level in 80 90; do
    full=$(zpool list -H -o name,capacity | awk -v at="$level" '$2 + 0 >= at {printf "%s %s full ", $1, $2}')
    if [ -z "$full" ]; then check "space-$level" true; else check "space-$level" false "$full"; fi
  done

  local failed down
  failed=$(systemctl list-units --state=failed --plain --no-legend | awk '{print $1}' |
    grep -vE '^commonty-(report|enrol)\.' || true)
  down=$(grep -xFf <(jq -r 'keys[]' "$SHED") <<<"$failed" || true)
  failed=$(grep -vxFf <(jq -r 'keys[]' "$SHED") <<<"$failed" | tr '\n' ' ' || true)
  if [ -z "${failed// /}" ]; then check services true; else check services false "failed: $failed"; fi
  if [ -z "$down" ]; then check shed true; else check shed false "$(shed "$down")"; fi

  restart

  local state=/var/lib/commonty/update/state.json rolled=
  if [ -s "$state" ]; then
    # a release that failed and has had no better one since
    rolled=$(jq -r '(.failed | max // -1) as $f | if $f > (.counter // -1) then $f else "" end' "$state")
  fi
  if [ -z "$rolled" ]; then check update true; else check update false "release 0.$rolled was refused or rolled back"; fi

  # which release this box keeps, whether one is on trial, whether it has
  # booted what it keeps: the order releases go out in waits on these
  # (workers/alerts). A check that is always well, so an older service
  # takes it as one
  local boot_id
  boot_id=$(cat /proc/sys/kernel/random/boot_id)
  if [ -s "$state" ]; then
    jq -c --arg bootId "$boot_id" '{name: "release", ok: true, detail: "", kept: .counter, trial: .trial.counter,
      booted: (.unbooted == null), bootId: $bootId, failed: (.failed | max),
      authorized: .authorized, rollback: .rollback}' "$state"
  else
    jq -cn --arg bootId "$boot_id" '{name: "release", ok: true, detail: "", kept: null, trial: null, booted: true, bootId: $bootId, failed: null}'
  fi

  local note=/var/lib/commonty/unlock-check
  if [ "$(systemctl show -p Result --value commonty-enrol.service)" = success ]; then
    check unlock true
  elif [ -s "$note" ]; then
    check unlock false "$(head -c 200 "$note")"
  else
    check unlock false "the unlock service did not take its check-in: it may not unlock after a restart"
  fi
  # it reached here, so it is not waiting at boot any more (os/base/disks/unlock/boot.sh)
  check unlock-wait true

  if [ -n "${TUNNEL_READY:-}" ]; then
    if ! systemctl is-active --quiet commonty-tunnel.service; then
      check tunnel false "the tunnel is not running: it cannot be reached from outside"
    elif ! curl -sf --max-time 5 -o /dev/null "$TUNNEL_READY"; then
      check tunnel false "the tunnel is not connected: it cannot be reached from outside"
    else
      check tunnel true
    fi
  fi

  local again
  again=$(restarting)
  if [ -z "$again" ]; then check restarting true; else check restarting false "keeps restarting: $again"; fi

  if [ "${STORAGE:-}" = 1 ]; then storage; fi
  if [ "${STORAGE:-}" = 1 ] || [ "${COMPUTE:-}" = 1 ]; then serving; fi
}

checks | jq -cs . | tr -d '\n' >"$work/report"
at=$(date +%s)
# HEARTBEAT (the timer's runs): a report the same as the last one taken this
# boot, sent less than HEARTBEAT seconds ago, is not sent again
last=/var/lib/commonty-report/last
sum=$(sha256sum <"$work/report" | cut -d' ' -f1)
boot=$(cat /proc/sys/kernel/random/boot_id)
if [ -n "${HEARTBEAT:-}" ] && [ -s "$last" ]; then
  read -r was when booted <"$last" || true
  if [ "${was:-}" = "$sum" ] && [ "${booted:-}" = "$boot" ] && [ $((at - ${when:-0})) -lt "$HEARTBEAT" ]; then exit 0; fi
fi
printf 'commonty report v1\0%s\0%s\0%s' "$BOX" "$at" "$(sha256sum <"$work/report" | cut -d' ' -f1)" >"$work/message"
if ! sign "$dir/sig"; then
  say "the TPM would not sign the report"
  exit 0
fi
signature=$(base64 -w0 <"$work/signature" | tr '+/' '-_' | tr -d '=')
status=$(jq -cn --arg box "$BOX" --argjson at "$at" --arg sig "$signature" --rawfile report "$work/report" \
  '{box: $box, at: $at, sig: $sig, report: $report}' |
  curl -sS --max-time 20 -o /dev/null -w '%{http_code}' -H 'content-type: application/json' \
    --data-binary @- "$ALERTS/api/report") || status=000
if [ "$status" = 200 ]; then echo "$sum $at $boot" >"$last"; else say "the report was not taken ($status)"; fi
