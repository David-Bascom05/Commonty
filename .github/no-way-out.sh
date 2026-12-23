#!/usr/bin/env bash
# Runs a command with no way out of the machine, as the caller: in a network
# namespace of its own with loopback only, so no run of the app's window can
# reach a live service, whatever it asks. For CI runners (it uses sudo).
set -euo pipefail
# (sudo drops PATH and the loader's path even with -E: handed on)
exec sudo -E unshare --net -- bash -c '
  set -eo pipefail
  ip link set lo up
  links=$(ip -o link show)
  if [[ -z $links ]] || grep -qv "^[0-9]*: lo:" <<< "$links"; then
    echo "there is a way out of this machine:" >&2; echo "$links" >&2; exit 1
  fi
  exec setpriv --reuid="$1" --regid="$2" --init-groups -- env HOME="$3" PATH="$4" LD_LIBRARY_PATH="$5" "${@:6}"' \
  - "$(id -u)" "$(id -g)" "$HOME" "$PATH" "${LD_LIBRARY_PATH:-}" "$@"
