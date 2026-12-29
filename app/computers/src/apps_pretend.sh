# A computer without Podman or systemd, for apps_tests.rs: each name below is a
# link to this file, first on the PATH. An app is a file `db` in each of its
# folders, `<what its owner wrote> v<version>`: a version brings an older one's
# forward as it starts, cannot read a newer one's, and one named `bad` spoils it.
#   $W/images/  the images there      $W/up/  the containers that run
#   $W/n        steps taken           $W/cut  the step, and how it is cut off
name=${0##*/}
step() {
  case "$name" in mv | cp | rm | mkdir | touch | chmod | mktemp | sync | podman | systemctl) ;; *) return ;; esac
  # only the job is cut off, and nothing once it was
  if [ -z "${IN_JOB:-}" ]; then return; fi
  read -r n <"$W/n"
  n=$((n + 1))
  echo $n >"$W/n"
  read -r at how <"$W/cut" || true
  if [ "$n" != "${at:-0}" ]; then return; fi
  case "$how $name" in
    "half cp") PATH=$REAL cp "$@"
      for last; do :; done
      # shellcheck disable=SC2046
      if [ -d "$last" ]; then PATH=$REAL; rm -f $(find "$last" -type f -newer "$W/began" -o -type f -name db | tail -n 1); fi ;;
    "half rm") for f; do PATH=$REAL find "$f" -type f 2>/dev/null; done | PATH=$REAL head -n 1 | PATH=$REAL xargs -r rm -f ;;
  esac
  echo "$n $name $*" >"$W/was-cut"
  read -r group <"$W/group"
  kill -9 "-$group"
  echo "$n $name" >"$W/not-cut"
}
step "$@"
PATH=$REAL
unitfile() { echo "$HOME/.config/containers/systemd/${1%.service}.container"; }
of() { sed -n "s/^Image=//p" "$1" | sed 's/.*://'; }
begin() {
  f=$(unitfile "$1")
  if [ ! -e "$f" ]; then return 5; fi
  if [ -e "$W/up/${1%.service}" ]; then return 0; fi
  if [ -e "$(sed -n 's/^ConditionPathExists=!//p' "$f" | sed "s|%h|$HOME|")" ]; then return 0; fi
  sed -n 's/^ExecCondition=//p' "$f" | sed "s|%h|$HOME|g; s|%t|$XDG_RUNTIME_DIR|g; s|/usr/bin/podman|podman|" >"$W/if"
  while read -r c; do PATH="$W/bin:$REAL" sh -c "unset IN_JOB; $c" || return 0; done <"$W/if"
  v=$(of "$f")
  for d in $(sed -n 's/^Volume=%h\(\/apps[^:]*\):.*/\1/p' "$f"); do
    d="$HOME$d"
    if [ ! -d "$d" ]; then return 1; fi
    read -r word has 2>/dev/null <"$d/db" || { word=empty has=v0; }
    case "$v" in
      # its first start on new data is cut off, and the next one runs on what it left
      half*) if [ "$word" = empty ] && [ ! -e "$W/halved" ]; then echo "half v1" >"$d/db"; : >"$W/halved"; echo 1 >"$W/restarts-${1%.service}"; : >"$W/up/${1%.service}"; return 0; fi
        echo "$word v1" >"$d/db" ;;
      bad*) echo "spoiled v9" >"$d/db"; echo 9 >"$W/restarts-${1%.service}"; return 0 ;;
      *) v=$(echo "$v" | sed 's/^\(.\).*/\1/')
        if [ "${has#v}" -gt "$v" ]; then echo 9 >"$W/restarts-${1%.service}"; return 0; fi
        echo "$word v$v" >"$d/db" ;;
    esac
  done
  echo 0 >"$W/restarts-${1%.service}"
  : >"$W/up/${1%.service}"
}
case "$name" in
  podman)
    case "$1" in
      unshare) shift; PATH="$W/bin:$REAL" exec "$@" ;;
      info) echo "$STORE" ;;
      image) [ -e "$W/images/$(echo "$3" | tr / _)" ] ;;
      pull) ;;
      tag) : >"$W/images/$(echo "$3" | tr / _)" ;;
      images) ls "$W/images" | tr _ / ;;
      rmi) rm -f "$W/images/$(echo "$2" | tr / _)" ;;
      exec) [ -e "$W/up/$2" ] ;;
    esac ;;
  systemctl)
    shift
    case "$1" in
      start) begin "$2" ;;
      # a name may be the beginning of several
      stop) shift; for u; do for f in "$W/up/"${u%.service}; do rm -f "$f"; done; done ;;
      show) case "$3:$4" in
        ActiveState:commonty-apps-*) echo inactive ;;
        ActiveState:*) if [ -e "$W/up/${4%.service}" ]; then echo active; else echo inactive; fi ;;
        NRestarts:*) if [ -e "$W/restarts-${4%.service}" ]; then cat "$W/restarts-${4%.service}"; else echo 0; fi ;; esac ;;
    esac ;;
  systemd-run)
    after=
    while :; do case "$1" in --setenv=*) export "${1#--setenv=}" ;; --property=ExecStopPost=*) after=${1#*Post=} ;; -*) ;; *) break ;; esac; shift; done
    PATH="$W/bin:$REAL" IN_JOB=1 setsid sh -c 'echo $$ >"$W/group"; exec "$@"' sh "$@" 2>>"$W/log" || true
    # a cut of the power leaves nobody to tidy up
    if [ -e "$W/power" ]; then exit 1; fi
    PATH="$W/bin:$REAL" sh -c "unset IN_JOB; $after" ;;
  sudo) shift; exec "$@" ;;
  # what these say of this computer is not this test's matter
  df) printf 'x\nx 1 1 %s 1 x\n' "$(cat "$W/free")" ;;
  loginctl | journalctl | ss | newuidmap | pasta) ;;
  boot) for f in "$HOME/.config/containers/systemd"/*.container; do if [ -e "$f" ]; then f=${f##*/}; begin "${f%.container}.service" || true; fi; done ;;
  *) exec "$name" "$@" ;;
esac
