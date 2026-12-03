# The firmware check against a stand-in for the firmware service
set -eu
mkdir -p bin
# a build has no /bin/sh: the stand-in names the shell there is
printf '#!%s\n' "$(command -v sh)" >bin/fwupdmgr
cat >>bin/fwupdmgr <<'FAKE'
case $1 in
  refresh) exit "${REFRESH:-0}" ;;
  get-devices) cat "$DEVICES" ;;
  get-updates) cat "$UPDATES" ;;
esac
FAKE
chmod +x bin/fwupdmgr
PATH=$PWD/bin:$PATH

echo '{"Devices":[]}' >none
echo '{"Devices":[{"Name":"System Firmware","Plugin":"uefi_capsule","Flags":["updatable"]}]}' >unknown
echo '{"Devices":[{"Name":"System Firmware","Plugin":"uefi_capsule","Flags":["updatable","supported"]}]}' >known
echo '{"Devices":[{"Name":"System Firmware","Releases":[{"Version":"1.14"}]}]}' >update

say() {
  want=$1
  shift
  env BIOS_VERSION=V1.07 SCREEN="$PWD/screen" "$@" bash -euo pipefail "$CHECK"
  grep -F "firmware V1.07: $want" screen
}
say "newer firmware is published: System Firmware: 1.14" DEVICES=known UPDATES=update
say "no newer firmware is published" DEVICES=known UPDATES=none
say "no newer firmware is published" DEVICES=known UPDATES=none REFRESH=2
say "the maker publishes no firmware for Linux" DEVICES=unknown UPDATES=none
say "could not look for newer firmware" DEVICES=known UPDATES=none REFRESH=1
say "could not look for newer firmware" DEVICES=/dev/null UPDATES=/dev/null
