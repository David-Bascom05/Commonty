# One report: each thing looked at, whether it is well, and if not what to do.
# Signed with the key the box asks the unlock service with. A box that is not
# enrolled yet, or cannot reach the service, ends quietly: silence is noticed
# from the other end.
#
# From the wrapper: BOX, ALERTS, PCR_BANK.
dir=/boot/commonty/unlock
[ -e "$dir/enrolled" ] || exit 0

check() {
  jq -cn --arg name "$1" --argjson ok "$2" --arg detail "${3:-}" '{name: $name, ok: $ok, detail: $detail}'
}

checks() {
  if [ "$(zpool status -x 2>&1)" = "all pools are healthy" ]; then
    check disks true
  else
    check disks false "a ZFS pool is not healthy: zpool status -x"
  fi

  local full level
  for level in 80 90; do
    full=$(zpool list -H -o name,capacity | awk -v at="$level" '$2 + 0 >= at {printf "%s %s full ", $1, $2}')
    if [ -z "$full" ]; then check "space-$level" true; else check "space-$level" false "$full"; fi
  done

  local failed
  failed=$(systemctl list-units --state=failed --plain --no-legend |
    awk '$1 !~ /^commonty-(report|enrol)\./ {printf "%s ", $1}')
  if [ -z "$failed" ]; then check services true; else check services false "failed: $failed"; fi

  local state=/var/lib/commonty/update/state.json rolled=
  if [ -s "$state" ]; then
    # a release that failed and has had no better one since
    rolled=$(jq -r '(.failed | max // -1) as $f | if $f > (.counter // -1) then $f else "" end' "$state")
  fi
  if [ -z "$rolled" ]; then check update true; else check update false "release 0.$rolled was refused or rolled back"; fi

  if [ "$(systemctl show -p Result --value commonty-enrol.service)" = success ]; then
    check unlock true
  else
    check unlock false "the unlock service did not take its check-in: it may not unlock after a restart"
  fi
}

checks | jq -cs . | tr -d '\n' >"$work/report"
at=$(date +%s)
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
[ "$status" = 200 ] || say "the report was not taken ($status)"
