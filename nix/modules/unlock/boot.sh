# In the initrd, once the system pool is imported and before it is mounted:
# open it. Tries the install's one-time key, then the two halves, and at every
# wait takes a key typed at the box. A wrong key opens nothing, so each one is
# simply tried. Waits for as long as it takes.
#
# From the unit: BOX, URL, WAIT (seconds between asks), and POOLS, the system
# pool first.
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
  zfs load-key "$system/enc" >/dev/null 2>&1
}

done_with() {
  local pool
  for pool in "${pools[@]}"; do write_pool_key "$1" "$pool" "/run/commonty/$pool.key"; done
  say "unlocked ($2)"
  exit 0
}

if [ -e "$files/bootstrap.priv" ]; then
  if key=$(unseal "$files/bootstrap") && opens "$key"; then done_with "$key" "the install's key"; fi
fi

# a release on trial that cannot open the disks must not wait for ever: after
# long enough it restarts, using up one of its tries, and in the end the
# release before it boots. That one has no tries to use up, and waits.
trial=/sys/firmware/efi/efivars/LoaderBootCountPath-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f

while true; do
  if [ -e "$trial" ] && [ "$SECONDS" -ge "$GIVE_UP" ] && [ -e "$files/half.priv" ]; then
    say "this release has waited long enough: restarting"
    systemctl --force reboot
    exit 1
  fi
  if [ -e "$files/half.priv" ] && [ -e "$files/sig.priv" ]; then
    case $(ask unlock unlock "$files/sig") in
      200)
        if half=$(unseal "$files/half" signed-boot) &&
          key=$(xor "$half" "$(cat "$work/answer")") && opens "$key"; then
          done_with "$key" "both halves"
        fi
        say "the two halves do not make this disk's key"
        ;;
      202) say "this box started somewhere new: approve it, or type its disk key" ;;
      403) say "the unlock service refused this box" ;;
      404) say "the unlock service keeps no half for this box" ;;
      000) say "the unlock service cannot be reached" ;;
      tpm) say "the TPM will not sign under this boot" ;;
      *) say "the unlock service gave an unexpected answer" ;;
    esac
  else
    say "this box is not enrolled with the unlock service"
  fi
  if typed=$(systemd-ask-password --timeout="$WAIT" "Disk key, or wait:" 2>/dev/null); then
    typed=$(printf '%s' "$typed" | tr -d ' -' | tr '[:upper:]' '[:lower:]')
    if [[ $typed =~ ^[0-9a-f]{64}$ ]] && opens "$typed"; then done_with "$typed" "typed"; fi
    say "that is not this box's disk key"
  fi
done
