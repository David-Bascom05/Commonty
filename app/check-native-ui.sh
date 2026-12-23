#!/usr/bin/env bash
# The same real-window fixtures as package.nix, against the native debug build.
set -euo pipefail
# No way out: every run of the window below is in a network namespace of its
# own with loopback only, so none can reach a live service, whatever it asks
if [[ -z ${UI_NO_NET:-} ]]; then
  # (sudo drops PATH and the loader's path even with -E: handed on)
  exec sudo -E unshare --net -- bash -c 'ip link set lo up && exec setpriv --reuid="$1" --regid="$2" --init-groups -- env UI_NO_NET=1 HOME="$3" PATH="$4" LD_LIBRARY_PATH="$5" bash "${@:6}"' \
    - "$(id -u)" "$(id -g)" "$HOME" "$PATH" "${LD_LIBRARY_PATH:-}" "$0" "$@"
fi
if ip -o link show | grep -qv '^[0-9]*: lo:'; then
  echo "the window's runs have a way out of this machine:" >&2; ip -o link show >&2; exit 1
fi
app_binary=$(realpath "${1:-../target/debug/commonty-app}")
ui_logs=${2:-"${RUNNER_TEMP:-/tmp}/commonty-native-ui"}
mkdir -p "$ui_logs"
ui_logs=$(realpath "$ui_logs")
# the runs' files in memory: the runner's disk stalls everything on it for
# up to a second at a time (its I/O pressure, in each case's -load.log), and
# the steps' budgets are the app's, not the runner's disk
ui_root=$(mktemp -d -p /dev/shm 2>/dev/null || mktemp -d)
# D-Bus may start xdg-document-portal for a case, which mounts its FUSE
# filesystem at that case's run/doc and outlives it: unmounted first, or
# the removal fails on it and fails the check after every case passed
cleanup() {
  local m
  while read -r m; do
    fusermount3 -u -z "$m" 2>/dev/null || fusermount -u -z "$m" 2>/dev/null || true
  done < <(awk -v r="$ui_root" '$2 == r || index($2, r "/") == 1 { print $2 }' /proc/self/mounts)
  rm -rf "$ui_root"
}
trap cleanup EXIT

for helper in commonty-cli git-remote-commonty git-lfs-commonty; do
  test -x "$(dirname "$app_binary")/$helper"
done

run_case() {
  local mode=$1 limit=$2 size=$3
  local case_dir="$ui_root/$mode"
  mkdir -p "$case_dir"/{data,config,cache,state,run,tmp,etc/gtk-3.0}
  printf '[Settings]\ngtk-decoration-layout=appmenu:close\n' > "$case_dir/etc/gtk-3.0/settings.ini"
  chmod 700 "$case_dir/run"
  # D-Bus activates services with its own environment, not the app's later
  # headless environment. Native keyring/portal daemons need separate homes:
  # their writes must neither touch nor disguise writes to the app sentinels.
  local service_dir="$ui_root/services-$mode"
  mkdir -p "$service_dir"/{data,config,cache,state,run,tmp,etc}
  chmod 700 "$service_dir/run"
  local -a services=(env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET "HOME=$service_dir"
    "XDG_DATA_HOME=$service_dir/data" "XDG_CONFIG_HOME=$service_dir/config"
    "XDG_CACHE_HOME=$service_dir/cache" "XDG_STATE_HOME=$service_dir/state"
    "XDG_RUNTIME_DIR=$service_dir/run" "XDG_CONFIG_DIRS=$service_dir/etc"
    "TMPDIR=$service_dir/tmp" GDK_BACKEND=x11)
  local -a isolated=(env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET "HOME=$case_dir" "XDG_DATA_HOME=$case_dir/data"
    "XDG_CONFIG_HOME=$case_dir/config" "XDG_CACHE_HOME=$case_dir/cache"
    "XDG_CONFIG_DIRS=$case_dir/etc" "XDG_STATE_HOME=$case_dir/state"
    "XDG_RUNTIME_DIR=$case_dir/run" "TMPDIR=$case_dir/tmp" GDK_BACKEND=x11
    # where the null sink isn't installed, the sound server tried first is a
    # socket that isn't there: "none" was a host name, looked up in DNS at
    # each first play, and a lost reply held the film at its start 5 s at a
    # time (5, 10 and 20 s first plays, all its pieces in by 100 ms)
    PULSE_SERVER=unix:/nonexistent "GST_PLUGIN_FEATURE_RANK=fakeaudiosink:MAX"
    # composited, as people's windows are: without it a playing video's frame
    # waits on the page while a pause on the page waits on that frame, and the
    # window hangs (WebKitGTK 2.52 with GStreamer 1.24, 2026-12-17)
    WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1
    WEBKIT_DISABLE_DMABUF_RENDERER=1 LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe)
  if [[ $mode != smoke ]]; then
    if env -u DISPLAY "${isolated[@]}" "$app_binary" "--$mode" > "$ui_logs/$mode-refused.log" 2>&1; then
      echo "--$mode ran without Xvfb" >&2; return 1
    fi
    grep -q 'refused' "$ui_logs/$mode-refused.log"
  fi
  local status=0
  # a window that stops answering: every thread's stack of the app and its
  # web process, once, into the logs (the cause of a hang, not just its time)
  ( while sleep 5; do
      grep -q 'the page stopped answering' "$ui_logs/$mode.log" 2>/dev/null || continue
      command -v gdb > /dev/null || sudo -n apt-get install -y -q gdb > /dev/null 2>&1 || true
      for p in $(pgrep -f "$app_binary --$mode") $(pgrep -x WebKitWebProces); do
        echo "== stacks of $p ($(cat /proc/$p/comm 2>/dev/null))"
        sudo -n gdb -p "$p" -batch -ex 'thread apply all bt 12' 2>/dev/null | grep -E '^(Thread|#)' || sudo -n cat /proc/$p/task/*/stack 2>/dev/null
      done > "$ui_logs/$mode-stacks.log" 2>&1
      break
    done ) &
  local watch=$!
  # the machine each second, beside the steps' own seconds: a step over its
  # budget is matched with the runner's CPU (idle, stolen), its disk (time
  # every task, or some task, stalled on I/O: /proc/pressure) and its busiest
  # processes at that moment
  ( stalled() { awk -v k="$2" '$1 == k { split($5, t, "="); print t[2] }' "/proc/pressure/$1" 2>/dev/null || echo 0; }
    started=$SECONDS; read -r _ u0 n0 s0 i0 w0 _ _ t0 _ < /proc/stat
    io0=$(stalled io some) iof0=$(stalled io full) cpu0=$(stalled cpu some)
    while sleep 1; do
      read -r _ u n s i w _ _ t _ < /proc/stat
      io=$(stalled io some) iof=$(stalled io full) cpu=$(stalled cpu some)
      all=$(( (u - u0) + (n - n0) + (s - s0) + (i - i0) + (w - w0) + (t - t0) ))
      (( all > 0 )) || continue
      idle=$(( 100 * (i - i0) / all )) steal=$(( 100 * (t - t0) / all ))
      iosome=$(( (io - io0) / 1000 )) iofull=$(( (iof - iof0) / 1000 )) cpusome=$(( (cpu - cpu0) / 1000 ))
      echo "$((SECONDS - started)) s: idle $idle%, steal $steal%, io stalled ${iosome} ms (all ${iofull} ms), cpu stalled ${cpusome} ms, load $(cut -d' ' -f1 /proc/loadavg)"
      (( idle < 15 || steal > 5 || iosome > 200 )) && ps -eo pcpu=,stat=,comm= --sort=-pcpu | head -4 | sed 's/^/    /'
      u0=$u n0=$n s0=$s i0=$i w0=$w t0=$t io0=$io iof0=$iof cpu0=$cpu
    done > "$ui_logs/$mode-load.log" 2>&1 ) &
  local load=$!
  "${services[@]}" timeout "$limit" xvfb-run -a -s "-screen 0 ${size}x24 -dpi 96" \
    dbus-run-session -- "${isolated[@]}" "$app_binary" "--$mode" > "$ui_logs/$mode.log" 2>&1 || status=$?
  kill "$watch" "$load" 2>/dev/null || true
  # each step over its budget, with the machine in the seconds around it
  awk -v load="$ui_logs/$mode-load.log" '
    BEGIN { while ((getline l < load) > 0) { split(l, f, " "); at[f[1]] = l } }
    /did not hold/ { held = $0; next }
    /^walk: [A-Za-z]+ \([0-9]+ s\)$/ {
      n = $0; sub(/.*\(/, "", n); sub(/ s\)$/, "", n)
      if (held != "") { print "--" $0 " " held; for (t = prev; t <= n; t++) if (t in at) print "    " at[t] }
      held = ""; prev = n
    }
  ' "$ui_logs/$mode.log" >&2 || true
  [[ -s "$ui_logs/$mode-stacks.log" ]] && { echo "--$mode stopped answering; stacks:" >&2; head -400 "$ui_logs/$mode-stacks.log" >&2; }
  if [[ $status != 0 ]]; then
    # the status says how it ended: 124 the time limit, 128+n a signal
    cat "$ui_logs/$mode.log" >&2; echo "--$mode ended with status $status" >&2; return 1
  fi
  cat "$ui_logs/$mode.log"
  if [[ $mode != smoke ]]; then
    # Native xvfb-run implementations may merge the child's output streams.
    # Verify the evidence itself, independent of which descriptor carried it.
    grep -q -- "--$mode: on Xvfb" "$ui_logs/$mode.log"
    find "$case_dir/data" "$case_dir/config" "$case_dir/cache" -mindepth 1 -print > "$ui_logs/$mode-unexpected-paths.log"
    if [[ -s "$ui_logs/$mode-unexpected-paths.log" ]]; then
      echo "--$mode wrote outside its isolated fixture:" >&2
      cat "$ui_logs/$mode-unexpected-paths.log" >&2
      return 1
    fi
  fi
}

run_case smoke 180 1280x800
# what a locked app answers, every call: seconds, so before the walk
run_case door-test 120 1280x800
grep -qF 'calls, a locked app gave nothing away' "$ui_logs/door-test.log"
# phones' kinds of video for Photos' walk, index first as Photos keeps them
samples=$ui_root/samples
bash "$(dirname "$0")/../tests/photos/samples.sh" ffmpeg "$samples"
ffmpeg -hide_banner -loglevel error -i "$samples/pixel-h264.mp4" -c copy -movflags +faststart "$samples/walk-pixel.mp4"
ffmpeg -hide_banner -loglevel error -i "$samples/iphone-hevc.mov" -c copy -movflags +faststart "$samples/walk-iphone.mov"
export WALK_VIDEO=$samples/walk-pixel.mp4 WALK_VIDEO_HEVC=$samples/walk-iphone.mov
# a film as films come, for Movies' player (rewrapped by ffmpeg on the path)
bash "$(dirname "$0")/../tests/movies/walk-film.sh" ffmpeg "$samples/walk-film.mkv"
export WALK_MOVIE=$samples/walk-film.mkv
run_case walk 1300 1400x900
grep -Eq '^walk: [0-9]+ screens, no errors$' "$ui_logs/walk.log"
grep -qF 'title bar: "appmenu:close" set to ":minimize,maximize,close"' "$ui_logs/walk.log"
# UI_AGENT=0: a walk split over machines runs it on one of them
if [[ ${UI_AGENT:-1} != 0 ]]; then
  run_case agent-test 950 1280x800
  grep -qF 'agent test: Developer settings from end to end, every step held' "$ui_logs/agent-test.log"
fi
