# What the box report says of its power (os/base/alerts/report.sh), from a
# /sys/class/power_supply made up here. usage: power.sh <report.sh>
set -euo pipefail

sed -n '/^check() {/,/^}/p; /^power() {/,/^}/p' "$1" >fns.sh
# shellcheck source=/dev/null
. ./fns.sh
export POWER_SUPPLIES=$PWD/sys

# supply <name> <file=value>...
supply() {
  mkdir -p "sys/$1"
  local name=$1 pair
  shift
  for pair in "$@"; do echo "${pair#*=}" >"sys/$name/${pair%%=*}"; done
}
# expect <ok> <detail> <what>
expect() {
  local said
  said=$(power)
  jq -e --argjson ok "$1" --arg detail "$2" '.name == "power" and .ok == $ok and .detail == $detail' <<<"$said" >/dev/null || {
    echo "FAIL: $3: $said" >&2
    exit 1
  }
  rm -rf sys
}

expect true "" "no supply at all"
supply AC type=Mains online=0
expect true "" "no battery: never a warning"
supply AC type=Mains online=1
supply BAT0 type=Battery capacity=55 status=Charging
expect true "" "on the mains"
supply AC type=Mains online=0
supply BAT0 type=Battery capacity=55 status=Discharging
expect false "running on battery, 55%" "the cord is out"
supply AC type=Mains online=0
supply usbc type=USB online=1
supply BAT0 type=Battery capacity=55
expect true "" "any one supply online is enough"
supply AC type=Mains online=0
supply mouse type=Battery scope=Device capacity=5 status=Discharging
expect true "" "a mouse's battery is not the box's"
supply hid type=USB scope=Device online=1
supply AC type=Mains online=0
supply BAT0 type=Battery capacity=7
expect false "running on battery, 7%" "nor does a device's supply feed it"
supply BAT0 type=Battery status=Discharging
expect false "running on battery" "no supply listed, the battery draining"
supply BAT0 type=Battery status=Full
expect true "" "no supply listed, the battery not draining"
