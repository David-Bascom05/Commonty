# In the initrd, once the system pool is imported and before it is mounted:
# open it. Tries the install's one-time key, then the two halves, and at every
# wait takes a key typed at the box. A wrong key opens nothing, so each one is
# simply tried. Waits for as long as it takes.
#
# From the unit: BOX, URL, WAIT (seconds between asks), POOLS, the system
# pool first, and ALERTS, the alerts service, told while the box waits.
CONSOLE=1
read -r -a pools <<<"$POOLS"
system=${pools[0]}
mkdir -p /run/commonty

esp=
loader=/sys/firmware/efi/efivars/LoaderDevicePartUUID-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f
if [ -r "$loader" ]; then
  esp=/dev/disk/by-partuuid/$(tail -c +5 "$loader" | tr -d '\0' | tr '[:upper:]' '[:lower:]')
fi
[ -n "$esp" ] || {
  say "the boot loader did not say which partition it booted from"
  exit 1
}
udevadm wait --timeout=90 "$esp"
mkdir -p "$work/esp" "$work/files"
mount -o ro "$esp" "$work/esp"
cp "$work/esp/commonty/unlock/"* "$work/files/" 2>/dev/null || true
umount "$work/esp"
files=$work/files

opens() {
  write_pool_key "$1" "$system" "/run/commonty/$system.key"
  # from this file, whatever the pool says: an enrolment cut short after it
  # changed the key leaves the pool naming a file that is gone
  zfs load-key -L "file:///run/commonty/$system.key" "$system/enc" >/dev/null 2>&1
}

done_with() {
  local pool
  for pool in "${pools[@]}"; do write_pool_key "$1" "$pool" "/run/commonty/$pool.key"; done
  say "unlocked ($2)"
  exit 0
}

# Waiting is an alert of its own, not just silence: a report signed as the
# running box signs them (os/base/alerts/report.sh), at most every five minutes.
# The running box's own reports say when it stopped waiting.
told=-300
waiting() {
  say "$1"
  [ -n "${ALERTS:-}" ] && [ -e "$files/sig.priv" ] && [ $((SECONDS - told)) -ge 300 ] || return 0
  told=$SECONDS
  local report at sig
  report="[{\"name\":\"unlock-wait\",\"ok\":false,\"detail\":\"waiting at boot to unlock: $1\"}]"
  at=$(date +%s)
  printf 'commonty report v1\0%s\0%s\0%s' "$BOX" "$at" \
    "$(printf '%s' "$report" | sha256sum | cut -d' ' -f1)" >"$work/message"
  sign "$files/sig" || return 0
  sig=$(base64 -w0 <"$work/signature" | tr '+/' '-_' | tr -d '=')
  curl -sS --max-time 10 -o /dev/null -H 'content-type: application/json' \
    --data "{\"box\":\"$BOX\",\"at\":$at,\"sig\":\"$sig\",\"report\":\"${report//\"/\\\"}\"}" \
    "$ALERTS/api/report" || true
}

if install_key_present; then
  if key=$(install_key_read) && opens "$key"; then done_with "$key" "the install's key"; fi
fi

# a release on trial that cannot open the disks must not wait for ever: after
# long enough it restarts, using up one of its tries, and in the end the
# release before it boots. That one has no tries to use up, and waits.
trial=/sys/firmware/efi/efivars/LoaderBootCountPath-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f

pause=$WAIT
misses=0
early=3
while true; do
  slower=
  soon=
  if [ -e "$trial" ] && [ "$SECONDS" -ge "$GIVE_UP" ] && [ -e "$files/half.priv" ]; then
    say "this release has waited long enough: restarting"
    systemctl --force reboot
    exit 1
  fi
  # the half first: the service is asked with the place made from it
  if [ -e "$files/half.priv" ] && [ -e "$files/sig.priv" ] && ! half=$(unseal "$files/half"); then
    say "the TPM will not open this box's half under this boot"
    slower=1
  elif [ -e "$files/half.priv" ] && [ -e "$files/sig.priv" ]; then
    PLACE=$(place_of "$half")
    case $(ask unlock unlock "$files/sig") in
      200)
        if key=$(xor "$half" "$(cat "$work/answer")") && opens "$key"; then
          done_with "$key" "both halves"
        fi
        waiting "the two halves do not make this disk's key"
        ;;
      202) waiting "this box started somewhere new: approve it, or type its disk key" ;;
      403) waiting "the unlock service refused this box" ;;
      404) waiting "the unlock service keeps no half for this box" ;;
      000)
        waiting "the unlock service cannot be reached"
        # just after power on the router has only not given an address yet
        if [ "$early" -gt 0 ] && [ "$SECONDS" -lt 15 ]; then
          early=$((early - 1)) soon=1
        else
          slower=1
        fi
        ;;
      tpm)
        say "the TPM will not sign under this boot"
        slower=1
        ;;
      *) waiting "the unlock service gave an unexpected answer" ;;
    esac
  else
    say "this box is not enrolled with the unlock service"
  fi
  # asking again soon where an answer may come soon (the network may only just
  # be up); less and less often where nothing has answered for a while
  rest=2
  if [ -z "$soon" ]; then
    if [ -n "$slower" ]; then misses=$((misses + 1)); else misses=0; fi
    if [ "$misses" -le 4 ]; then pause=$WAIT; else pause=$((pause * 2 > 300 ? 300 : pause * 2)); fi
    rest=$pause
  fi
  if typed=$(systemd-ask-password --timeout="$rest" "Disk key, or wait:" 2>/dev/null); then
    typed=$(printf '%s' "$typed" | tr -d ' -' | tr '[:upper:]' '[:lower:]')
    if [[ $typed =~ ^[0-9a-f]{64}$ ]] && opens "$typed"; then done_with "$typed" "typed"; fi
    say "that is not this box's disk key"
  fi
done
