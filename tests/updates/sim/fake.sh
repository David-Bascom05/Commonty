# The box's programs, as sim.py stands in for them: `fake.sh <program> args`.
# $SIM is the box; $PROFILE the system profile. Every call is counted, and the
# fault in $SIM/fault ("<mode> <call>") happens at its call
# shellcheck disable=SC2153
program=$1
shift

n=0
[ -r "$SIM/calls" ] && read -r n <"$SIM/calls"
n=$((n + 1))
echo "$n" >"$SIM/calls"
if [ -r "$SIM/fault" ]; then
  read -r mode at <"$SIM/fault"
  if [ "$n" = "$at" ]; then
    # what it was, for the report and known.json
    case $program in
      switch) echo "switch-to-configuration $2" >"$SIM/hit" ;;
      *) echo "$program $1" >"$SIM/hit" ;;
    esac
    case $mode in
      fail) exit 1 ;;
      power)
        : >"$SIM/power-cut"
        kill -KILL 0
        ;;
      kill) kill -KILL 0 ;;
    esac
  fi
fi

current() { readlink -f /run/current-system; }

case $program in
  curl)
    # the source's files, unless the running system cannot reach it
    for a; do
      case ${prev:-} in --output) to=$a ;; esac
      prev=$a
      url=$a
    done
    cp "$SIM/source/${url##*/}" "$to" 2>/dev/null || exit 22
    ;;
  date) echo 04 ;;
  df) printf 'Avail\n1000000000\n' ;;
  zpool) echo "all pools are healthy" ;;
  nix-store) ;;
  nix)
    for a; do path=$a; done
    printf '{"%s":{"narHash":"sha256:x","narSize":1}}\n' "$path"
    ;;
  nix-env)
    # --profile P --set S: a generation, as far as the profile points
    ln -sfn "$4" "$2.new" && mv -T "$2.new" "$2"
    ;;
  systemd-run)
    # ... <system>/bin/switch-to-configuration test
    while [ $# -gt 2 ]; do shift; done
    echo "${1%/bin/switch-to-configuration}" >"$SIM/revert"
    ;;
  switch)
    system=$1
    case $2 in
      test)
        ln -sfn "$system" /run/current-system.new && mv -T /run/current-system.new /run/current-system
        # the cord pulled while this release is being tried
        if [ -e "$system/unplugs" ]; then echo 0 >/sys/class/power_supply/AC/online; fi
        if [ -e "$system/hangs" ]; then
          : >"$SIM/hung"
          kill -KILL 0
        fi
        ;;
      boot)
        # what the profile holds becomes the newest entry, with two tries; an
        # entry that is there already keeps what it has, and becomes newest
        profile=$(readlink -f "$PROFILE")
        tries=$(sed -n "s|^$profile ||p" "$SIM/loader")
        sed -i "\|^$profile |d" "$SIM/loader"
        echo "$profile ${tries:-2}" >>"$SIM/loader"
        ;;
    esac
    ;;
  systemctl)
    case $1 in
      is-active)
        shift
        [ "$1" = --quiet ] && shift
        if [ "$1" = sshd.service ] && [ -e "$(current)/unhealthy" ]; then exit 3; fi
        ;;
      list-units) ;;
      stop) rm -f "$SIM/revert" ;;
      reboot) : >"$SIM/reboot" ;;
      is-failed) [ -e "$SIM/boot-check-failed" ] || exit 1 ;;
    esac
    ;;
esac
exit 0
