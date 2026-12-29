# One-click apps on a computer (docs/design/compute-apps.md), run there by its
# owner's own login (apps.rs), which puts `set -- <what> [app]` before it, and
# for an install or an update what the app is:
#   rev series memory disk port   its recipe's numbers; the port it would have here
#   ups      a line for each container: its name, a tab, how it says it is up
#   images   a line for each: its local name, its hash, where to fetch it
#   envs     a line for each: a container's setting, and @password or @key
#   units    the files Quadlet reads, each after a line `### name`
# What it knows of an app is in the owner's ~/.config/commonty-apps/<app>, the
# app's data in ~/apps/<app>: both in the backup, and kept by a Reset. The
# images are the system's, in a store of their own.
set -eu
umask 077
what=$1 app=${2:-}
XDG_RUNTIME_DIR="/run/user/$(id -u)"
export XDG_RUNTIME_DIR
all="$HOME/.config/commonty-apps"
me="$all/$app"
data="$HOME/apps/$app"
quadlets="$HOME/.config/containers/systemd"
store="/var/lib/commonty-apps/$(id -u)"
export CONTAINERS_STORAGE_CONF="$all/storage.conf"

user() { systemctl --user "$@"; }
job() { case "$(user show -P ActiveState "commonty-apps-$1.service")" in activating | active | reloading) ;; *) return 1 ;; esac; }
# in the order they start; the last is the one it is opened at
services() { sed 's/	.*//' "$all/$1/ups" 2>/dev/null; }

one() {
  a=$1 is="0 - 0"
  if [ -s "$all/$a/is" ]; then is=$(cat "$all/$a/is"); fi
  if job "$a"; then echo "$a $(cat "$all/$a/doing" 2>/dev/null || echo installing) $is"
    return
  fi
  why=$(head -n 1 "$all/$a/failed" 2>/dev/null | cut -c1-200)
  if [ ! -s "$all/$a/is" ]; then
    if [ -n "$why" ]; then echo "$a failed $is $why"; fi
  elif [ -e "$all/$a/off" ]; then echo "$a stopped $is $why"
  elif [ ! -d "$store" ] || ! command -v podman >/dev/null; then echo "$a gone $is $why"
  else
    s=running
    # the first that is not up says how it is
    for c in $(services "$a"); do
      case "$(user show -P ActiveState "commonty-$a-$c.service")" in
        active) ;;
        activating) if [ "$(user show -P NRestarts "commonty-$a-$c.service")" -gt 5 ]; then s=down; else s=starting; fi; break ;;
        *) s=down; break ;;
      esac
    done
    # a Reset took its images, and another app has the store again already
    if [ "$s" != running ]; then
      for i in $(sed -n "s/^Image=//p" "$quadlets/commonty-$a"-*.container 2>/dev/null); do podman image exists "$i" || s=gone; done
    fi
    echo "$a $s $is $why"
  fi
}

free() { df -Pk "$1" | awk 'NR == 2 { print int($4 / 1024) }'; }
state() {
  . /etc/os-release
  echo "room $(awk '/^MemTotal/ { print int($2 / 1024) }' /proc/meminfo) $(awk '/^MemAvailable/ { print int($2 / 1024) }' /proc/meminfo) $(free /var) $(free "$HOME") $ID"
  for d in "$all"/*/; do
    if [ -d "$d" ]; then one "$(basename "$d")"; fi
  done
}

# what goes on after this login ended. One at a time, by a lock that nothing
# begun here keeps (-o): two that install
# packages or fill the disk would be in each other's way
job='set -eu
umask 077
what=$1 app=$2
as_root() { if [ "$(id -u)" = 0 ]; then "$@"; else sudo -n "$@"; fi; }
user() { systemctl --user "$@"; }
said=$(mktemp)
fail() { printf "%s\n" "$1" >"$me/failed"; rm -f "$said"; exit 1; }
# a step, and its own words where it fails
try() {
  if ! "$@" >"$said" 2>&1; then
    cat "$said" >&2
    why=$(grep -iE "^ *(E:|error)|failed to|no match|cannot|no space left" "$said" | tail -n 1 | sed "s/^ *//" | cut -c1-200)
    fail "${why:-$(tail -n 1 "$said" | cut -c1-200)}"
  fi
}
# lets go of the images of this app but those named in $1. By name, never by what
# they are: another app may have the same one under a name of its own
ours() {
  podman images --format "{{.Repository}}:{{.Tag}}" --filter "reference=localhost/commonty/$app-*" | while read -r i; do
    case "$i" in "localhost/commonty/$app-"*) case "$1" in *"$i "*) ;; *) podman rmi "$i" >/dev/null 2>&1 || true ;; esac ;; esac
  done
}
units() { ls "$quadlets/commonty-$app"-*.container 2>/dev/null || true; }
names() { sed "s/	.*//" "$me/ups" 2>/dev/null || true; }
# in one word: each brings the others back up otherwise
down() { for c in $(names); do set -- "$@" "commonty-$app-$c.service"; done; if [ $# -gt 0 ]; then user stop "$@" 2>/dev/null || true; fi; }
up() {
  user daemon-reload
  for c in $(names); do user reset-failed "commonty-$app-$c.service" 2>/dev/null || true; done
  for c in $(names); do user start "commonty-$app-$c.service" || return 1; done
  n=0
  while IFS="	" read -r c how; do
    until eval "podman exec commonty-$app-$c $how" >/dev/null 2>&1 </dev/null; do
      n=$((n + 1))
      # a small computer takes long the first time; none is waited for that
      # ends again and again
      if [ $n -gt 900 ] || [ "$(user show -P NRestarts "commonty-$app-$c.service")" -gt 5 ]; then return 1; fi
      sleep 2
    done
  done <"$me/ups"
}
# what one cut off left
rm -rf "$me/failed" "$all"/.new.*

if [ "$what" = remove ] || [ "$what" = wipe ]; then
  down
  # shellcheck disable=SC2046
  rm -f $(units) "$me/is" "$me/off"
  user daemon-reload
  if command -v podman >/dev/null; then
    ours ""
  fi
  if [ "$what" = wipe ]; then
    # its install may have failed before Podman was there
    if command -v podman >/dev/null; then try podman unshare rm -rf "$data"; else try rm -rf "$data"; fi
    rm -rf "$me"
  fi
  rm -f "$said"
  exit 0
fi

# Podman, and what a user without root needs beside it
if ! command -v podman >/dev/null || ! command -v newuidmap >/dev/null || ! { command -v slirp4netns || command -v pasta; } >/dev/null; then
  . /etc/os-release
  case "$ID" in
    ubuntu | debian)
      try as_root apt-get -o DPkg::Lock::Timeout=600 update
      try as_root env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=600 install -y --no-install-recommends podman uidmap slirp4netns passt catatonit dbus-user-session ;;
    fedora) try as_root dnf install -y --setopt=install_weak_deps=False podman shadow-utils-subid passt catatonit ;;
    *) fail "apps are not on this system yet" ;;
  esac
fi
try as_root install -d -m 711 /var/lib/commonty-apps
try as_root install -d -m 700 -o "$(id -un)" "$store"
# came with the packages, after the login that began this: without it Podman
# counts its containers in groups of its own, that a later login may not enter
user daemon-reload
user start dbus.socket 2>/dev/null || true
# they run while nobody is logged in
loginctl enable-linger 2>/dev/null || try as_root loginctl enable-linger "$(id -un)"
# older Podmans without root take only the last line, newer ones only the
# second and warn of the last; in the home folder the images would be in every
# backup
printf "[storage]\ndriver = \"overlay\"\ngraphroot = \"%s\"\nrunroot = \"%s/commonty-apps\"\nrootless_storage_path = \"%s\"\n" "$store" "$XDG_RUNTIME_DIR" "$store" >"$CONTAINERS_STORAGE_CONF"
if podman info 2>&1 >/dev/null | grep -q "rootless_storage_path is deprecated"; then sed -i /^rootless_storage_path/d "$CONTAINERS_STORAGE_CONF"; fi
at=$(podman info --format "{{.Store.GraphRoot}}" 2>/dev/null || true)
if [ "$at" != "$store" ]; then fail "Podman keeps its images in ${at:-no place}, not in $store"; fi

# each by its hash, from the first place that gives it: what has another hash
# is no answer
printf "%s\n" "$images" | while read -r name hash places; do
  if podman image exists "$name"; then continue; fi
  got=
  for p in $places; do
    if podman pull -q "$p@$hash" >"$said" 2>&1; then got="$p@$hash"; break; fi
    cat "$said" >&2
  done
  if [ -z "$got" ]; then try podman pull -q "$p@$hash"; got="$p@$hash"; fi
  try podman tag "$got" "$name"
  podman untag "$got" "$got" >/dev/null 2>&1 || true
done || exit 1

# its first password and key are made once: its data was made with them
touch "$me/words"
printf "%s\n" "$envs" | while read -r c name of; do
  if [ -z "$name" ] || grep -qs "^$name=" "$me/env-$c"; then continue; fi
  before=${of%@*} of=@${of##*@}
  # the same word is the same everywhere in one app
  v=$(sed -n "s/^$of=//p" "$me/words")
  if [ -z "$v" ]; then v=$(od -An -tx1 -N16 /dev/urandom | tr -d " \n"); echo "$of=$v" >>"$me/words"; fi
  echo "$name=$before$v" >>"$me/env-$c"
done

port=${had_port:-0}
if [ "$port" = 0 ]; then
  port=$opens
  while [ -n "$(ss -Hltn "sport = :$port")" ] || grep -qs " $port\$" "$all"/*/is; do port=$((port + 1)); done
fi
fresh=$(mktemp -d "$all/.new.XXXXXX")
printf "%s\n" "$units" | sed "s/@PORT@/$port/" | awk -v d="$fresh/" "/^### /{ f = d \$2; next } { print > f }"

if [ "$what" = update ]; then
  down
  # a copy to go back to, on the disk of the data
  try podman unshare rm -rf "$HOME/apps/.$app.before"
  need=$(podman unshare du -sk "$data" | cut -f1)
  if [ "$((need + 262144))" -gt "$(df -Pk "$HOME" | awk "NR == 2 { print \$4 }")" ]; then
    up || true
    rm -rf "$fresh"
    fail "no room to copy its data before the update: it takes $((need / 1024)) MB"
  fi
  if ! podman unshare cp -a "$data" "$HOME/apps/.$app.before"; then
    up || true
    rm -rf "$fresh"
    fail "its data could not be copied before the update"
  fi
  mkdir "$fresh/before"
  # shellcheck disable=SC2046
  mv $(units) "$me/ups" "$fresh/before/"
fi
mkdir -p "$quadlets"
mv "$fresh"/*.container "$quadlets/"
printf "%s\n" "$ups" >"$me/ups"
# closed to others by the folder above: inside, an app has users of its own
folders() {
  mkdir -p "$data"
  printf "%s\n" "$keeps" | while read -r k; do if [ ! -d "$data/$k" ]; then mkdir "$data/$k"; chmod 755 "$data/$k"; fi; done
  printf "%s\n" "$files" | while IFS= read -r l; do
    case "$l" in
      "### "*) f="$data/${l#"### "}"; if [ -e "$f" ]; then f=/dev/null; fi ;;
      ?*) printf "%s\n" "$l" >>"$f" ;;
    esac
  done
}
# data of an app that never came up belongs to nobody: a first start cut short, as by
# the power, leaves what the next one trips over. Never what was there before
anew() { down; podman unshare rm -rf "$data" && folders; }
if [ -e "$me/first" ]; then anew; elif [ ! -e "$data" ]; then touch "$me/first"; fi
folders
began=$(date +%s)
if up || { [ -e "$me/first" ] && anew && up; }; then
  rm -f "$me/first"
  echo "$rev $series $port" >"$me/is"
  rm -f "$me/off"
  if [ "$what" = update ]; then podman unshare rm -rf "$HOME/apps/.$app.before"; fi
  # images of the ones before
  ours "$images"
  rm -rf "$fresh" "$said"
  exit 0
fi
why=$(for c in $(names); do journalctl --user -q -u "commonty-$app-$c.service" --since "@$began" -o cat --no-pager 2>/dev/null; done |
  grep -iE "error|fatal|cannot|denied" | grep -v "^See \|^Job for\|OK\$" | tail -n 1 | tr -cd "[:print:]" | cut -c1-160 || true)
down
# shellcheck disable=SC2046
rm -f $(units)
if [ "$what" = update ]; then
  mv "$fresh"/before/*.container "$quadlets/"
  mv "$fresh/before/ups" "$me/ups"
  podman unshare rm -rf "$data"
  mv "$HOME/apps/.$app.before" "$data"
  rm -rf "$fresh"
  if up; then fail "the update did not start, and the version before is back${why:+: $why}"; fi
  fail "neither the update nor the version before starts${why:+: $why}"
fi
user daemon-reload
rm -rf "$fresh"
fail "it did not start${why:+: $why}"'

# begins it, for what runs on
begin() {
  mkdir -p "$me"
  if job "$app"; then return; fi
  echo "$1" >"$me/doing"
  user reset-failed "commonty-apps-$app.service" 2>/dev/null || true
  # linger first: without it the owner's units end with this login
  loginctl enable-linger 2>/dev/null || sudo -n loginctl enable-linger "$(id -un)" 2>/dev/null || true
  # shellcheck disable=SC2154
  systemd-run --user -q --expand-environment=no --unit="commonty-apps-$app" --description="Commonty app: $app" \
    --setenv=me="$me" --setenv=all="$all" --setenv=data="$data" --setenv=quadlets="$quadlets" --setenv=store="$store" \
    --setenv=CONTAINERS_STORAGE_CONF="$CONTAINERS_STORAGE_CONF" --setenv=PATH="$PATH" \
    --setenv=rev="${rev:-}" --setenv=series="${series:-}" --setenv=opens="${opens:-}" --setenv=had_port="$(cut -d ' ' -f 3 "$me/is" 2>/dev/null || true)" \
    --setenv=images="${images:-}" --setenv=envs="${envs:-}" --setenv=units="${units:-}" --setenv=ups="${ups:-}" --setenv=keeps="${keeps:-}" --setenv=files="${files:-}" \
    "$(command -v flock)" -o "$all/lock" /bin/sh -c "$job" sh "$what" "$app" || job "$app" # begun by another at the same moment
}

mkdir -p "$all"
case "$what" in
  state) state ;;
  install) begin installing; one "$app" ;;
  update) begin updating; one "$app" ;;
  remove | wipe) begin removing; one "$app" ;;
  stop) touch "$me/off"; for c in $(services "$app"); do set -- "$@" "commonty-$app-$c.service"; done; shift 2; user stop "$@"; one "$app" ;;
  start) rm -f "$me/off" "$me/failed"; for c in $(services "$app"); do user start "commonty-$app-$c.service"; done; one "$app" ;;
  password) sed -n 's/^@password=//p' "$me/words" ;;
esac
