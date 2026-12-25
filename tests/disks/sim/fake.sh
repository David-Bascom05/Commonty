# The programs a box's disk key scripts run, as sim.py stands in for them:
# `fake.sh <program> args`. $SIM is the box. Every call is counted, and the
# fault in $SIM/fault ("<mode> <call>") happens at its call
# shellcheck disable=SC2154
program=$1
shift

n=0
[ -r "$SIM/calls" ] && read -r n <"$SIM/calls"
n=$((n + 1))
echo "$n" >"$SIM/calls"
if [ -r "$SIM/fault" ]; then
  read -r mode at <"$SIM/fault"
  if [ "$n" = "$at" ]; then
    echo "$program ${1:-}" >"$SIM/hit"
    case $mode in
      fail) exit 1 ;;
      power)
        : >"$SIM/power-cut"
        kill -KILL 0
        ;;
    esac
  fi
fi

# the value after a flag
after() {
  want=$1
  shift
  while [ $# -gt 1 ]; do
    if [ "$1" = "$want" ]; then
      echo "$2"
      return
    fi
    shift
  done
}

case $program in
  # the TPM: a sealed object is its contents, the install's key a file
  tpm2_createprimary) : >"$(after -c "$@")" ;;
  tpm2_startauthsession) : >"$(after -S "$@")" ;;
  tpm2_policypcr) out=$(after -L "$@") && [ -n "$out" ] && : >"$out" ;;
  tpm2_flushcontext) ;;
  tpm2_create)
    echo public >"$(after -u "$@")"
    if [ -n "$(after -i "$@")" ]; then cat >"$(after -r "$@")"; else echo signing-key >"$(after -r "$@")"; fi
    ;;
  tpm2_load)
    # an empty or missing object does not load
    priv=$(after -r "$@")
    [ -s "$priv" ] || exit 1
    cp "$priv" "$(after -c "$@")"
    ;;
  tpm2_unseal)
    [ ! -e "$SIM/tpm-fails" ] || { echo >>"$SIM/tpm-fails"; exit 1; }
    cat "$(after -c "$@")"
    ;;
  tpm2_sign) echo signature >"$(after -o "$@")" ;;
  tpm2_readpublic) echo spki >"$(after -o "$@")" ;;
  tpm2_nvreadpublic) [ -e "$SIM/nv" ] || exit 1 ;;
  tpm2_nvundefine) rm -f "$SIM/nv" ;;
  tpm2_nvdefine) : >"$SIM/nv" ;;
  tpm2_nvwrite) cat >"$SIM/nv" ;;
  tpm2_nvread) cat "$SIM/nv" ;;
  # ZFS: each pool has a key on disk, and is loaded until the box restarts
  zpool) for a; do [ ! -e "$SIM/absent/$a" ] || exit 1; done ;;
  zfs)
    for a; do dataset=$a; done
    name=${dataset%/enc}
    [ ! -e "$SIM/absent/$name" ] || exit 1
    pool=$SIM/pools/${dataset%/enc}
    case $1 in
      get) if [ -e "$SIM/loaded/${dataset%/enc}" ]; then echo available; else echo unavailable; fi ;;
      set)
        v=$2
        echo "${v#keylocation=file://}" >"$pool/keylocation"
        ;;
      load-key)
        [ ! -e "$SIM/loaded/${dataset%/enc}" ] || exit 1
        file=$(after -L "$@")
        file=${file#file://}
        [ -n "$file" ] || read -r file <"$pool/keylocation"
        [ "$(od -An -v -tx1 "$file" | tr -d ' \n')" = "$(cat "$pool/key")" ] || exit 1
        : >"$SIM/loaded/${dataset%/enc}"
        ;;
      change-key)
        [ -e "$SIM/loaded/${dataset%/enc}" ] || exit 1
        for a; do case $a in keylocation=*) file=${a#keylocation=file://} ;; esac done
        od -An -v -tx1 "$file" | tr -d ' \n' >"$pool/key.new"
        echo "$file" >"$pool/keylocation"
        mv "$pool/key.new" "$pool/key"
        ;;
    esac
    ;;
  # the recovery recipient: what is encrypted to it, its holder can read
  age) cat >"$(after -o "$@")" ;;
  # the unlock service: it keeps the first half it is given
  curl)
    out=$(after -o "$@")
    data=$(after --data "$@")
    url=
    for a; do case $a in http*) url=$a ;; esac done
    # an hour's waits (sim.py): "<until> <code> <seconds it takes>" by the clock
    if [ -r "$SIM/weather" ]; then
      read -r now <"$SIM/clock"
      while read -r until code takes; do
        [ "$now" -lt "$until" ] || continue
        echo $((now + takes)) >"$SIM/clock"
        printf %s "$code"
        [ "$code" != 000 ] || exit 7
        exit 0
      done <"$SIM/weather"
    fi
    case $url in
      */api/unlock | */api/unlock/checkin)
        if [ -e "$SIM/share" ]; then
          cat "$SIM/share" >"$out"
          printf 200
        else
          printf 404
        fi
        ;;
      */api/unlock/share)
        if [ ! -e "$SIM/share" ]; then
          share=${data#*\"share\":\"}
          printf '%s' "${share%%\"*}" >"$SIM/share"
        fi
        printf 200
        ;;
      *) printf 200 ;;
    esac
    ;;
  # what /boot holds reaches the disk
  sync)
    rm -rf "$SIM/durable"
    cp -a /boot/. "$SIM/durable"
    ;;
  mount)
    for a; do to=$a; done
    cp -a /boot/. "$to"
    ;;
  umount) rm -rf "${1:?}"/* ;;
  udevadm | ip | ping | systemctl) ;;
  # nobody is at the box
  systemd-ask-password)
    if [ -r "$SIM/clock" ]; then
      read -r now <"$SIM/clock"
      for a; do case $a in --timeout=*) wait=${a#--timeout=} ;; esac done
      echo "$wait" >>"$SIM/waits"
      echo $((now + wait)) >"$SIM/clock"
      [ $((now + wait)) -ge 3600 ] || exit 1
    fi
    : >"$SIM/stuck"
    kill -KILL 0
    ;;
esac
exit 0
