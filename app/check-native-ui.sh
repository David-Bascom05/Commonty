#!/usr/bin/env bash
# The same real-window fixtures as package.nix, against the native debug build.
set -euo pipefail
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

# phones' kinds of video for Photos' walk, index first as Photos keeps them
samples=$ui_root/samples
bash "$(dirname "$0")/../tests/photos/samples.sh" ffmpeg "$samples"
ffmpeg -hide_banner -loglevel error -i "$samples/pixel-h264.mp4" -c copy -movflags +faststart "$samples/walk-pixel.mp4"
ffmpeg -hide_banner -loglevel error -i "$samples/iphone-hevc.mov" -c copy -movflags +faststart "$samples/walk-iphone.mov"
export WALK_VIDEO=$samples/walk-pixel.mp4 WALK_VIDEO_HEVC=$samples/walk-iphone.mov
# a film as films come, for Movies' player (rewrapped by ffmpeg on the path)
bash "$(dirname "$0")/../tests/movies/walk-film.sh" ffmpeg "$samples/walk-film.mkv"
export WALK_MOVIE=$samples/walk-film.mkv
# MEASUREMENT ONLY (ci/470-photos): Photos opened first, in a fresh process each
# time, beside a timer of this machine's own in another process
python3 -u -c '
import time
last = time.monotonic()
while True:
    time.sleep(0.005)
    now = time.monotonic()
    if now - last > 0.03:
        print(round(time.time() * 1000), round((now - last) * 1000))
    last = now
' > "$ui_logs/machine-gaps.log" &
beside=$!
sudo apt-get install -y -q fatrace linux-tools-azure "linux-tools-$(uname -r)" > /dev/null 2>&1 || true
perf=$(ls /usr/lib/linux-tools*/*/perf /usr/lib/linux-tools/*/perf 2>/dev/null | head -1)
echo "perf: $perf"
disk() { awk '$3 ~ /^(sd[a-z]|nvme[0-9]n1|vd[a-z])$/ { r += $6 } END { print r / 2048 }' /proc/diskstats; }
for try in $(seq "${TRIES:-2}"); do
  rm -rf "$ui_root/walk" "$ui_root/services-walk"
  tracers=()
  if [[ $try == 1 && -n $perf ]]; then
    sudo "$perf" record -a -g -F 999 -e cpu-clock -k CLOCK_MONOTONIC -o /tmp/probe.data > /dev/null 2>&1 & tracers+=($!)
    sudo "$perf" trace -a -F maj --no-syscalls -T -o /tmp/probe-maj.log > /dev/null 2>&1 & tracers+=($!)
    sudo "$perf" trace -a -T --duration 8 -o /tmp/probe-slow.log > /dev/null 2>&1 & tracers+=($!)
    sudo fatrace -tt -o /tmp/probe-files.log > /dev/null 2>&1 & tracers+=($!)
    offset=$(python3 -c 'import time; print(time.time() - time.monotonic())')
    sleep 3
  fi
  before=$(disk)
  WALK_SECTIONS=photos WALK_UNTIL=PhotosFirstPaint run_case walk 300 1400x900 > /dev/null 2>&1 || true
  echo "try $try: $(grep -m1 -o 'first paint .*' "$ui_logs/walk.log")"
  echo "try $try: $(awk -v a="$(disk)" -v b="$before" 'BEGIN { print a - b }') MB read from disk"
  cp "$ui_logs/walk.log" "$ui_logs/try-$try.log"
  if [[ ${#tracers[@]} -gt 0 ]]; then
    sudo pkill -INT -x perf || true
    sudo pkill -INT -x fatrace || true
    sleep 15
    click=$(grep -m1 -o 'clicked at [0-9]*' "$ui_logs/walk.log" | grep -o '[0-9]*')
    echo "-- files the web process read or opened from the click to 250 ms after it, in order"
    sudo awk -v a="$click" '$2 ~ /^WebKitWebProc/ && $1*1000 >= a && $1*1000 <= a+250 { printf "%d ms %s %s\n", $1*1000-a, $3, $NF }' /tmp/probe-files.log | awk '!seen[$3" "$4]++' | head -150 || true
    echo "-- major faults of the web process (all of try 1), by file"
    sudo grep WebKitWebProc /tmp/probe-maj.log | grep -o '=> [^@]*' | sort | uniq -c | sort -rn | head -30 || true
    echo "-- system calls of 8 ms and more, web process"
    sudo grep WebKitWebProc /tmp/probe-slow.log | grep -v -E 'futex|poll|select|epoll|nanosleep' | head -60 || true
    echo "-- samples"
    timeout 420 sudo "$perf" script --no-inline -i /tmp/probe.data -F comm,pid,tid,time,ip,sym,dso > /tmp/probe.samples 2>/dev/null || true
    timeout 120 python3 ../app/probe-report.py /tmp/probe.samples "$click" "$offset" || true
    sudo cp /tmp/probe-maj.log /tmp/probe-slow.log /tmp/probe-files.log "$ui_logs/"; sudo chmod a+r "$ui_logs"/probe-*.log
  fi
done
kill "$beside"
echo "machine gaps over 30 ms, as [wall ms, length]:"
cat "$ui_logs/machine-gaps.log"
