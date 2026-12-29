# One-click apps on a computer (docs/design/compute-apps.md), run there by its
# owner's own login (apps.rs), which puts `set -- <what> [app]` before it, and
# for an install or an update what the app is:
#   rev series memory disk port   its recipe's numbers; the port it would have here
#   ups      a line for each container: its name, a tab, how it says it is up
#   images   a line for each: its local name, its hash, where to fetch it
#   envs     a line for each: a container's setting, and @password or @key
#   confs    a container's settings file, after a line `### container`
#   units    the files Quadlet reads, each after a line `### name`
# What it knows of an app is in the owner's ~/.config/commonty-apps/<app>, the
# app's data in ~/apps/<app>: both in the backup, and kept by a Reset. The
# images are the system's, in a store of their own.
#
# Data a version may have changed is never the only one there is. Before any
# version starts on data that was there, a whole copy of it stands at
# ~/apps/.<app>.before, and what ran before in <app>/before. While that copy
# stands the data is not settled: every job puts it back first, and nothing but
# the job may start the app (apps.rs, `unit`), so nobody works in what will be
# replaced. It has that name only once it is whole, and loses it in one step
# when the new version is up. Whatever goes is moved aside first, deleted last.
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
  a=$1 is="0 - 0" from="$all/$1"
  # cut off: what is true of it is what will be put back
  if [ -e "$HOME/apps/.$a.before" ]; then from="$all/$a/before"; fi
  if [ -s "$from/is" ]; then is=$(cat "$from/is"); fi
  is="$is $(cat "$all/$a/tried" 2>/dev/null || echo 0)"
  if job "$a"; then echo "$a $(cat "$all/$a/doing" 2>/dev/null || echo installing) $is"
    return
  fi
  why=$(head -n 1 "$all/$a/failed" 2>/dev/null | cut -c1-200)
  if [ ! -s "$from/is" ]; then
    if [ -z "$why" ] && { [ -e "$all/$a/first" ] || [ -n "$(ls -d "$HOME/apps/.$a".* 2>/dev/null)" ]; }; then why="it was cut off before it was done"; fi
    if [ -n "$why" ]; then echo "$a failed $is $why"; fi
  elif [ "$from" != "$all/$a" ]; then echo "$a cut $is"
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
# only while this runs may an app start on data that is not settled
: >"$now"
trap "rm -f \"$said\" \"$now\"" EXIT
fail() { printf "%s\n" "$1" >"$me/failed"; exit 1; }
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
down() {
  set --
  for c in $({ names; units | sed "s/.*\/commonty-$app-//; s/\.container\$//"; } | sort -u); do set -- "$@" "commonty-$app-$c.service"; done
  if [ $# -gt 0 ]; then user stop "$@" 2>/dev/null || true; fi
  for c; do
    case "$(user show -P ActiveState "$c")" in active | activating | deactivating | reloading) fail "it does not stop" ;; esac
  done
}
up() {
  user daemon-reload
  for c in $(names); do user reset-failed "commonty-$app-$c.service" 2>/dev/null || true; done
  for c in $(names); do user start "commonty-$app-$c.service" || return 1; done
  n=0 idle=0
  while IFS="	" read -r c how; do
    until eval "podman exec commonty-$app-$c $how" >/dev/null 2>&1 </dev/null; do
      n=$((n + 1))
      # a small computer takes long the first time; none is waited for that
      # ends again and again
      if [ $n -gt 900 ] || [ "$(user show -P NRestarts "commonty-$app-$c.service")" -gt 5 ]; then return 1; fi
      # nor for one that systemd was not let start
      if [ "$(user show -P ActiveState "commonty-$app-$c.service")" = inactive ]; then idle=$((idle + 1)); else idle=0; fi
      if [ $idle -gt 15 ]; then return 1; fi
      sleep 2
    done
  done <"$me/ups"
}
copy="$HOME/apps/.$app.before"
settled() { sync -f "$me"; }
aside() { if [ -e "$1" ]; then mv "$1" "$(mktemp -d "$HOME/apps/.$app.gone.XXXXXX")/" || fail "$1 cannot be moved"; fi; }
# what was moved aside, or was never whole. Some of it is only Podman
# able to delete; without Podman it waits
junk() {
  rm -rf "$me/.before" "$all"/.new.*
  if [ ! -e "$copy" ]; then rm -rf "$me/before"; fi
  set -- "$HOME/apps/.$app.copying" "$HOME/apps/.$app.gone."*
  if command -v podman >/dev/null; then podman unshare rm -rf "$@" || true; else rm -rf "$@" 2>/dev/null || true; fi
}
# what says which version it is and how it runs
about() { ls -d "$1"/is "$1"/was "$1"/ups "$1"/env-* "$1"/conf-* 2>/dev/null || true; }
# the data as it is and what runs on it, whole before it has its name
save() {
  rm -rf "$me/.before"
  mkdir "$me/.before"
  # shellcheck disable=SC2046
  for f in $(about "$me") $(units); do cp -p "$f" "$me/.before/" || return 1; done
  podman unshare rm -rf "$HOME/apps/.$app.copying"
  podman unshare cp -a "$data" "$HOME/apps/.$app.copying" || return 1
  settled
  rm -rf "$me/before"
  mv "$me/.before" "$me/before" && settled && mv "$HOME/apps/.$app.copying" "$copy" && settled
}
# puts that copy back, with what ran on it. Cut off anywhere, the next one does
# it again: the copy keeps its name until it is the data
back() {
  if [ ! -e "$copy" ]; then return 0; fi
  down
  if [ -d "$me/before" ]; then
    # shellcheck disable=SC2046
    rm -f $(units) $(about "$me")
    mkdir -p "$quadlets"
    for f in $(about "$me/before"); do cp -p "$f" "$me/" || fail "the version before cannot be put back"; done
    for f in "$me"/before/*.container; do if [ -e "$f" ]; then cp -p "$f" "$quadlets/" || fail "the version before cannot be put back"; fi; done
  fi
  settled
  aside "$data"
  mv "$copy" "$data" || fail "its data cannot be put back: it is in $copy"
  settled
  user daemon-reload
}
rm -f "$me/failed"
if [ -e "$me/is" ] || [ -e "$me/was" ]; then rm -f "$me/first"; fi

if [ "$what" = wipe ]; then
  down
  # shellcheck disable=SC2046
  rm -f $(units)
  user daemon-reload
  # the copy first: alone it would be put back
  aside "$copy"
  aside "$data"
  rm -f "$me/is" "$me/was"
  junk
  if command -v podman >/dev/null; then ours ""; fi
  rm -rf "$me"
  exit 0
fi
if [ -e "$copy" ]; then
  back
  # it runs while the rest is fetched
  for c in $(names); do if [ -e "$me/is" ]; then user start "commonty-$app-$c.service" 2>/dev/null || true; fi; done
fi
junk
if [ "$what" = start ]; then
  if [ -e "$me/is" ] && ! up; then fail "it did not start"; fi
  exit 0
fi
if [ "$what" = remove ]; then
  down
  # shellcheck disable=SC2046
  rm -f $(units)
  user daemon-reload
  # the version its data is of stays with it
  if [ -e "$me/is" ]; then mv "$me/is" "$me/was"; fi
  rm -f "$me/off" "$me/tried"
  if command -v podman >/dev/null; then ours ""; fi
  exit 0
fi

# never an older version on the data of a newer one, nor one whose files are others
if [ -e "$data" ] && of=$(cat "$me/is" 2>/dev/null || cat "$me/was" 2>/dev/null); then
  had_rev=${of%% *} had=${of#* } had=${had%% *}
  if [ "$had" != "$series" ]; then fail "its data here is of version $had, and version $series cannot read it"; fi
  if [ "$had_rev" -gt "$rev" ]; then fail "its data here is of a newer version than this Commonty has: update Commonty first"; fi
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

# its first password and key are made once: its data was made with them. The
# same word is the same everywhere in one app
touch "$me/words"
word() {
  if ! grep -q "^$1=" "$me/words"; then echo "$1=$(od -An -tx1 -N16 /dev/urandom | tr -d " \n")" >>"$me/words"; fi
  sed -n "s/^$1=//p" "$me/words"
}

port=${had_port:-0}
if [ "$port" = 0 ]; then
  port=$opens
  while [ -n "$(ss -Hltn "sport = :$port")" ] || grep -qs " $port\$" "$all"/*/is; do port=$((port + 1)); done
fi
fresh=$(mktemp -d "$all/.new.XXXXXX")
printf "%s\n" "$units" | sed "s/@PORT@/$port/" | awk -v d="$fresh/" "/^### /{ f = d \$2; next } { print > f }"

# closed to others by the folder above: inside, an app has users of its own
folders() {
  mkdir -p "$data"
  printf "%s\n" "$keeps" | while read -r k; do if [ ! -d "$data/$k" ]; then mkdir "$data/$k"; chmod 755 "$data/$k"; fi; done
  # each has its name once it is whole; one that is there is its owner'"'"'s
  printf "%s\n" "$files" | {
    f=
    while IFS= read -r l; do
      case "$l" in
        "### "*) if [ -n "$f" ]; then mv "$f.new" "$f"; fi
          f="$data/${l#"### "}"
          if [ -e "$f" ]; then f=; else : >"$f.new"; fi ;;
        ?*) if [ -n "$f" ]; then printf "%s\n" "$l" >>"$f.new"; fi ;;
      esac
    done
    if [ -n "$f" ]; then mv "$f.new" "$f"; fi
  }
}
# data of an app that never came up belongs to nobody: a first start cut short, as by
# the power, leaves what the next one trips over. Never what was there before
nobodys() { [ -e "$me/first" ] && [ ! -e "$me/is" ] && [ ! -e "$me/was" ]; }
anew() { down; aside "$data"; folders; }
# one that was begun twice on new data may have been cut off while it made it: a
# database then runs, and lets nobody in
whole() {
  if ! nobodys; then return 0; fi
  for c in $(names); do if [ "$(user show -P NRestarts "commonty-$app-$c.service")" != 0 ]; then return 1; fi; done
}

if nobodys; then anew
elif [ ! -e "$data" ]; then rm -f "$me/is" "$me/was"; touch "$me/first"; settled
else
  need=$(podman unshare du -sk "$data" | cut -f1)
  if [ "$((need + 262144))" -le "$(df -Pk "$HOME" | awk "NR == 2 { print \$4 }")" ]; then
    down
    if ! save; then
      junk
      if [ -e "$me/is" ]; then up || true; fi
      fail "its data could not be copied first"
    fi
  # the very version that wrote it, as after a Reset, changes nothing in it
  elif [ "${had_rev:-} ${had:-}" != "$rev $series" ]; then
    rm -rf "$fresh"
    fail "no room to copy its data first: it takes $((need / 1024)) MB"
  fi
fi
down
# shellcheck disable=SC2046
rm -f $(units) "$me/off"
printf "%s\n" "$envs" | while read -r c name of; do
  if [ -z "$name" ] || grep -qs "^$name=" "$me/env-$c"; then continue; fi
  echo "$name=${of%@*}$(word "@${of##*@}")" >>"$me/env-$c"
done
c=
printf "%s\n" "$confs" | while IFS= read -r l; do
  case "$l" in
    "### "*) c=${l#"### "}; : >"$me/conf-$c"; chmod 644 "$me/conf-$c" ;;
    *" @"*) echo "${l%@*}$(word "@${l##*@}")" >>"$me/conf-$c" ;;
    ?*) printf "%s\n" "$l" >>"$me/conf-$c" ;;
  esac
done
mkdir -p "$quadlets"
mv "$fresh"/*.container "$quadlets/"
printf "%s\n" "$ups" >"$me/ups"
folders
began=$(date +%s)
if { up && whole; } || { nobodys && anew && up && whole; }; then
  settled
  echo "$rev $series $port" >"$me/is.new"
  mv "$me/is.new" "$me/is"
  # from here on the data is the new version'"'"'s
  aside "$copy"
  settled
  rm -f "$me/first" "$me/was" "$me/tried"
  # images of the ones before
  ours "$images"
  junk
  exit 0
fi
why=$(for c in $(names); do journalctl --user -q -u "commonty-$app-$c.service" --since "@$began" -o cat --no-pager 2>/dev/null; done |
  grep -iE "error|fatal|cannot|denied" | grep -v "^See \|^Job for\|OK\$" | tail -n 1 | tr -cd "[:print:]" | cut -c1-160 || true)
# not tried again by itself; a later version is
echo "$rev" >"$me/tried"
if [ -e "$copy" ]; then
  back
  if [ ! -e "$me/is" ]; then
    junk
    fail "it did not start, and its data is as it was${why:+: $why}"
  fi
  if up; then s="the update did not start, and the version before is back"; else s="neither the update nor the version before starts"; fi
  junk
  fail "$s${why:+: $why}"
fi
down
if [ ! -e "$me/is" ]; then
  # shellcheck disable=SC2046
  rm -f $(units)
  user daemon-reload
fi
junk
fail "it did not start${why:+: $why}"'

# begins it, for what runs on
begin() {
  mkdir -p "$me"
  if job "$app"; then return; fi
  echo "$1" >"$me/doing"
  user reset-failed "commonty-apps-$app.service" 2>/dev/null || true
  # linger first: without it the owner's units end with this login
  loginctl enable-linger 2>/dev/null || sudo -n loginctl enable-linger "$(id -un)" 2>/dev/null || true
  # begun and then cut off, but not by the power: it runs on nothing unsettled
  now="$XDG_RUNTIME_DIR/commonty-apps-$app"
  after="rm -f '$now'; if [ -e '$HOME/apps/.$app.before' ] || [ ! -e '$me/is' ]; then systemctl --user stop 'commonty-$app-*.service'; fi"
  # shellcheck disable=SC2154
  systemd-run --user -q --expand-environment=no --unit="commonty-apps-$app" --description="Commonty app: $app" --property=ExecStopPost="/bin/sh -c \"$after\"" \
    --setenv=me="$me" --setenv=now="$now" --setenv=all="$all" --setenv=data="$data" --setenv=quadlets="$quadlets" --setenv=store="$store" \
    --setenv=CONTAINERS_STORAGE_CONF="$CONTAINERS_STORAGE_CONF" --setenv=PATH="$PATH" \
    --setenv=rev="${rev:-}" --setenv=series="${series:-}" --setenv=opens="${opens:-}" --setenv=had_port="$(cut -d ' ' -f 3 "$me/is" 2>/dev/null || true)" \
    --setenv=images="${images:-}" --setenv=envs="${envs:-}" --setenv=confs="${confs:-}" --setenv=units="${units:-}" --setenv=ups="${ups:-}" --setenv=keeps="${keeps:-}" --setenv=files="${files:-}" \
    "$(command -v flock)" -o "$all/lock" /bin/sh -c "$job" sh "$what" "$app" || job "$app" # begun by another at the same moment
}

mkdir -p "$all"
case "$what" in
  state) state ;;
  install) begin installing; one "$app" ;;
  update) begin updating; one "$app" ;;
  remove | wipe) begin removing; one "$app" ;;
  stop) touch "$me/off"; for c in $(services "$app"); do set -- "$@" "commonty-$app-$c.service"; done; shift 2; user stop "$@"; one "$app" ;;
  start) if [ -e "$HOME/apps/.$app.before" ]; then
      rm -f "$me/off"
      begin starting
      one "$app"
      exit
    fi
    rm -f "$me/off" "$me/failed"; for c in $(services "$app"); do user start "commonty-$app-$c.service"; done; one "$app" ;;
  password) sed -n 's/^@password=//p' "$me/words" ;;
esac
