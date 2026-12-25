#!/usr/bin/env bash
# The status instance (os/services/control/status.sh) against a made-up curl:
# what it writes, and that without internet it writes nothing
set -eu
run=$(mktemp -d)
mkdir "$run/bin"
cat >"$run/bin/curl" <<'CURL'
#!/bin/sh
for url; do :; done
case " $DEAD " in *" $url "*) exit 7 ;; esac
CURL
chmod +x "$run/bin/curl"
# units: $UNITS are installed, $STOPPED of them are not running
cat >"$run/bin/systemctl" <<'CTL'
#!/bin/sh
for unit; do :; done
case " $UNITS " in *" $unit "*) ;; *) exit 1 ;; esac
case "$1" in
is-active) case " $STOPPED " in *" $unit "*) exit 3 ;; esac ;;
is-failed) case " $STOPPED " in *" $unit "*) ;; *) exit 1 ;; esac ;;
esac
CTL
chmod +x "$run/bin/systemctl"
UNITS=
STOPPED=
export UNITS STOPPED
look() {
  DEAD=$1 PATH=$run/bin:$PATH ONCE=1 RUNTIME_DIRECTORY=$run OUTSIDE=https://outside \
    GIT_HEALTH=http://git CHECKS_FILE=$run/checks.json \
    CHECKS="website=https://web mail=https://mail" bash -eu -o pipefail "$2" "${3:-}"
}
fail() {
  echo "status-instance: $1" >&2
  exit 1
}
script=$1
# the instance, and what it cannot check
look "https://mail" "$script"
want='[{"service":"website","errors":[]},{"service":"mail","errors":[{"kind":"unreachable"}]}]'
[ "$(cat "$run/instance.json")" = "$want" ] || fail "wrote $(cat "$run/instance.json")"
look "" "$script" own
[ "$(cat "$run/seen.json")" = "$want" ] || fail "did not pass the instance's look on: $(cat "$run/seen.json")"
look "https://outside" "$script"
[ ! -e "$run/instance.json" ] || fail "said something without internet"

# what the box itself serves, by its own checks
UNITS="commonty-storage.service commonty-git.service commonty-compute.service"
rows() {
  look "$1" "$script" own
  for want in "${@:2}"; do
    grep -qF "$want" "$run/seen.json" || fail "no $want in $(cat "$run/seen.json")"
  done
}
rows "" '"service":"files","errors":[]' '"service":"movies","errors":[]' '"service":"git","errors":[]' '"service":"computers","errors":[]'
STOPPED="commonty-compute.service"
echo '[{"name":"storage","ok":false,"stuck":true},{"name":"disks","ok":true}]' >"$run/checks.json"
rows "http://git" '"service":"photos","errors":[{"kind":"own","of":"boxes-disputed"}]' \
  '"service":"git","errors":[{"kind":"own","of":"repository-unreachable"}]' \
  '"service":"computers","errors":[{"kind":"own","of":"compute-stopped"}]'
echo '[{"name":"disks","ok":false}]' >"$run/checks.json"
rows "" '"service":"files","errors":[{"kind":"own","of":"check-piece-failed"}]'
rm -rf "$run"
