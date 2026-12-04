# On the installer: ask the Linux firmware service about this machine and say
# what it answered, on the screen and to `commonty probe`. A maker that
# publishes nothing there is said to, rather than "up to date". Nothing is
# installed from here: the admin updates firmware by hand, before installing.
#
# BIOS_VERSION and SCREEN may be set by a test.
version=${BIOS_VERSION:-$(cat /sys/class/dmi/id/bios_version)}
screen=${SCREEN:-/run/commonty-firmware.issue}

# 2 is its "nothing new to fetch"
refreshed=0
fwupdmgr refresh --force >/dev/null || refreshed=$?
devices=$(fwupdmgr get-devices --json) || devices=
updates=$(fwupdmgr get-updates --json) || true

# the machine's own firmware: whether the service has anything of its maker's,
# and the newer version if it offers one
system='.Devices[]? | select(.Plugin == "uefi_capsule" and (.Name | test("System Firmware")))'
known=$(jq -r "[$system | .Flags[]? | select(. == \"supported\")] | length" <<<"$devices") || known=
newer=$(jq -r '.Devices[]? | select(.Releases | length > 0) | "\(.Name): \(.Releases[0].Version)"' <<<"$updates") || newer=

if [ -n "$newer" ]; then
  answer="newer firmware is published: ${newer//$'\n'/; }"
elif [ "$refreshed" != 0 ] && [ "$refreshed" != 2 ]; then
  answer="could not look for newer firmware"
elif [ -z "$devices" ] || [ -z "$known" ]; then
  answer="could not look for newer firmware"
elif [ "$known" = 0 ]; then
  answer="the maker publishes no firmware for Linux: look on their website"
else
  answer="no newer firmware is published"
fi

line="firmware $version: $answer"
echo "$line"
# the screen reads backslashes as its own words
printf '%s\n\n' "${line//\\/}" >"$screen"
agetty --reload || true
