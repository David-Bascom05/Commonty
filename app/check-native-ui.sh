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

# a web process that dies leaves a core where the kernel is told to put it
# (in memory beside the runs' files, gone with them): the signal that ended it
# is the pattern's %s. Its text is read below with the symbols of its
# libraries from debuginfod, so the log holds the backtrace and not a file
core_dir=$ui_root/cores
mkdir -p "$core_dir"
core_before=$(cat /proc/sys/kernel/core_pattern 2>/dev/null || true)
sudo -n sysctl -qw "kernel.core_pattern=$core_dir/core.%e.%p.%s" 2>/dev/null || true
restore_cores() { [[ -z $core_before ]] || sudo -n sysctl -qw "kernel.core_pattern=$core_before" 2>/dev/null || true; }
trap 'restore_cores; cleanup' EXIT

# the backtrace of every thread of a core, with the debug symbols of the
# libraries it ran (WebKitGTK, GStreamer, glibc) fetched by build id
core_text() {
  command -v gdb > /dev/null || sudo -n apt-get install -y -q gdb > /dev/null 2>&1 || true
  DEBUGINFOD_URLS=${DEBUGINFOD_URLS:-https://debuginfod.ubuntu.com} timeout 600 gdb -batch \
    -ex 'set debuginfod enabled on' -ex 'set pagination off' -ex 'set print frame-arguments none' \
    -ex 'info threads' -ex 'thread apply all bt 30' "$1" "$2" 2>&1 | grep -E '^(Thread|#|Program terminated|\*|  [0-9]+ +Thread|warning: .*(debuginfo|build-id))'
}

# the web processes alive now, each with its state and size
web_processes_now() {
  local p out=""
  for p in $(pgrep -x WebKitWebProces); do
    out+="$p ($(awk '/^State:/ {s=$2} /^VmRSS:/ {r=$2} /^Threads:/ {t=$2} END {print "state " s ", " r " kB, " t " threads"}' "/proc/$p/status" 2>/dev/null)) "
  done
  echo "${out:-none alive}"
}

for helper in commonty-cli git-remote-commonty git-lfs-commonty; do
  test -x "$(dirname "$app_binary")/$helper"
done

run_case() {
  # `name`: the logs' and the fixture's, when one mode runs more than once
  local mode=$1 limit=$2 size=$3 name=${4:-$1}
  local case_dir="$ui_root/$name"
  mkdir -p "$case_dir"/{data,config,cache,state,run,tmp,etc/gtk-3.0}
  printf '[Settings]\ngtk-decoration-layout=appmenu:close\n' > "$case_dir/etc/gtk-3.0/settings.ini"
  chmod 700 "$case_dir/run"
  # D-Bus activates services with its own environment, not the app's later
  # headless environment. Native keyring/portal daemons need separate homes:
  # their writes must neither touch nor disguise writes to the app sentinels.
  local service_dir="$ui_root/services-$name"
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
    # window hangs (WebKitGTK 2.52 with GStreamer 1.24, 2026-12-17).
    # WEBKIT_DISABLE_DMABUF_RENDERER=1 leaves the web process without its
    # threaded compositor all the same, and the player then hangs in far
    # seeks about once in 500 (docs/design/app.md, "The window's web
    # process"). Without it the walk is composited by software GL and the
    # Movies steps' first paint and seek (budgets of 100 ms) take 180 to 240
    # ms here (36 to 49 and 83 to 90 ms with it), so it stays until the
    # walk has a GPU or the compositor's software path is faster
    WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1
    LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe)
  # the film player's window is composited, as people's are: its steps seek
  # in a playing film, and have no budget the software path misses
  [[ $name == walk-player ]] || isolated+=(WEBKIT_DISABLE_DMABUF_RENDERER=1)
  if [[ $mode != smoke ]]; then
    if env -u DISPLAY "${isolated[@]}" "$app_binary" "--$mode" > "$ui_logs/$name-refused.log" 2>&1; then
      echo "--$mode ran without Xvfb" >&2; return 1
    fi
    grep -q 'refused' "$ui_logs/$name-refused.log"
  fi
  local status=0
  # a window that stops answering: whether its web process lives, and every
  # thread's stack of it and of the app, once, into the logs (the cause of a
  # hang, not just its time). The web process first and whole, its main thread
  # at the top: the job's
  # output shows only the log's first lines, and the app's own threads (500)
  # had cut the web process's off
  ( while sleep 5; do
      grep -q 'the page stopped answering' "$ui_logs/$name.log" 2>/dev/null || continue
      command -v gdb > /dev/null || sudo -n apt-get install -y -q gdb > /dev/null 2>&1 || true
      {
        echo "== web process when the page stopped answering: $(web_processes_now)"
        for p in $(pgrep -x WebKitWebProces) $(pgrep -f "$app_binary --$mode"); do
          echo "== stacks of $p ($(cat /proc/$p/comm 2>/dev/null))"
          sudo -n gdb -p "$p" -batch -ex 'thread apply all -ascending bt 24' 2>/dev/null | grep -E '^(Thread|#)' || sudo -n cat /proc/$p/task/*/stack 2>/dev/null
        done
      } > "$ui_logs/$name-stacks.log" 2>&1
      # a process that lives but does not answer: its core, read with the
      # symbols of its libraries (debuginfod), into the logs as text
      for p in $(pgrep -x WebKitWebProces); do
        exe=$(readlink "/proc/$p/exe" 2>/dev/null) || continue
        ( cd "$ui_root" && sudo -n gdb -p "$p" -batch -ex "gcore $ui_root/hung-core.$p" > /dev/null 2>&1 ) || continue
        core_text "$exe" "$ui_root/hung-core.$p" > "$ui_logs/$name-hung-core-$p.log" 2>&1 || true
        rm -f "$ui_root/hung-core.$p"
      done
      break
    done ) &
  local watch=$!
  # the web process through the walk, each second: its pid, state and size,
  # and when one is gone (a crash is not a hang: the page stops answering
  # in both) what the kernel said of it and what core it left
  ( declare -A known=()
    started=$SECONDS
    while sleep 1; do
      now=" $(pgrep -x WebKitWebProces | tr '\n' ' ')"
      for p in $now; do
        if [[ -z ${known[$p]:-} ]]; then
          known[$p]=$(readlink "/proc/$p/exe" 2>/dev/null)
          echo "$((SECONDS - started)) s: web process $p begins (${known[$p]})"
        fi
      done
      for p in "${!known[@]}"; do
        if [[ $now != *" $p "* ]]; then
          echo "$((SECONDS - started)) s: web process $p GONE"
          sudo -n dmesg 2>/dev/null | grep -i -E "oom|killed process|WebKitWebProces.*(segfault|trap|general protection)" | tail -5 | sed 's/^/    kernel: /'
          ls "$core_dir"/core.*."$p".* 2>/dev/null | sed 's/^/    core: /'
          # its backtrace at once, in the background (the walk goes on, and
          # the core is large): the signal is the core's last number, the
          # crashing thread the first one printed
          ( sleep 8; for c in "$core_dir"/core.*."$p".*; do
              [[ -e $c ]] || continue
              core_text "${known[$p]:-/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/WebKitWebProcess}" "$c" > "$ui_logs/$name-core-$p.log" 2>&1
              rm -f "$c"
            done ) &
          unset "known[$p]"
        fi
      done
      (( (SECONDS - started) % 10 == 0 )) && echo "$((SECONDS - started)) s: web process $(web_processes_now)"
    done > "$ui_logs/$name-webprocess.log" 2>&1 ) &
  local webwatch=$!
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
    done > "$ui_logs/$name-load.log" 2>&1 ) &
  local load=$!
  # 1024 open files and no more, as where a system gives an app only that: a
  # page that takes a thread for each of hundreds of pictures ends there
  "${services[@]}" sh -c 'ulimit -n 1024; ulimit -c unlimited 2> /dev/null || ulimit -c "$(ulimit -Hc)"; exec "$@"' sh timeout "$limit" xvfb-run -a -s "-screen 0 ${size}x24 -dpi 96" \
    dbus-run-session -- "${isolated[@]}" "$app_binary" "--$mode" > "$ui_logs/$name.log" 2>&1 || status=$?
  kill "$watch" "$webwatch" "$load" 2>/dev/null || true
  # a web process that died: how, in the log (its signal in the core's name)
  local core gone
  # one still ending may be writing its core
  for ((gone = 0; gone < 100; gone++)); do pgrep -x WebKitWebProces > /dev/null || break; sleep 0.1; done
  # a core found by the watch above is read 8 s after: its reader's turn first
  [[ -z $(find "$core_dir" -name 'core.*' -print -quit) ]] || sleep 10
  for core in "$ui_logs/$name"-core-*.log; do
    [[ -s $core ]] || continue
    echo "--$mode: the web process died; its core, read ($(basename "$core"); the signal is in the core's own name: core.<thread>.<pid>.<signal>, in the kernel's line below):" >&2
    head -60 "$core" >&2
  done
  for core in "$core_dir"/core.*; do
    [[ -e $core ]] || continue
    echo "--$mode: a core not yet read: $(basename "$core")" >&2
    core_text "/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/WebKitWebProcess" "$core" > "$ui_logs/$name-core.log" 2>&1 || true
    head -60 "$ui_logs/$name-core.log" >&2
    rm -f "$core"
  done
  [[ -s "$ui_logs/$name-webprocess.log" ]] && grep -q 'GONE' "$ui_logs/$name-webprocess.log" && { echo "--$mode: a web process went away:" >&2; grep -A6 GONE "$ui_logs/$name-webprocess.log" >&2; }
  # each step over its budget, with the machine in the seconds around it
  awk -v load="$ui_logs/$name-load.log" '
    BEGIN { while ((getline l < load) > 0) { split(l, f, " "); at[f[1]] = l } }
    /did not hold/ { held = $0; next }
    /^walk: [A-Za-z]+ \([0-9]+ s\)$/ {
      n = $0; sub(/.*\(/, "", n); sub(/ s\)$/, "", n)
      if (held != "") { print "--" $0 " " held; for (t = prev; t <= n; t++) if (t in at) print "    " at[t] }
      held = ""; prev = n
    }
  ' "$ui_logs/$name.log" >&2 || true
  [[ -s "$ui_logs/$name-stacks.log" ]] && { echo "--$mode stopped answering; stacks:" >&2; head -400 "$ui_logs/$name-stacks.log" >&2; }
  for core in "$ui_logs/$name"-hung-core-*.log; do [[ -s $core ]] && { echo "--$mode: the hung web process's core, read: $core" >&2; head -150 "$core" >&2; }; done
  if [[ $status != 0 ]]; then
    # the status says how it ended: 124 the time limit, 128+n a signal
    cat "$ui_logs/$name.log" >&2; echo "--$mode ended with status $status" >&2; return 1
  fi
  cat "$ui_logs/$name.log"
  if [[ $mode != smoke ]]; then
    # Native xvfb-run implementations may merge the child's output streams.
    # Verify the evidence itself, independent of which descriptor carried it.
    grep -q -- "--$mode: on Xvfb" "$ui_logs/$name.log"
    find "$case_dir/data" "$case_dir/config" "$case_dir/cache" -mindepth 1 -print > "$ui_logs/$name-unexpected-paths.log"
    if [[ -s "$ui_logs/$name-unexpected-paths.log" ]]; then
      echo "--$mode wrote outside its isolated fixture:" >&2
      cat "$ui_logs/$name-unexpected-paths.log" >&2
      return 1
    fi
  fi
}

# the tests beside the walk that this machine runs (.github/units.py, BESIDE):
# all, unless told; "none" where another runs them
beside=,${UI_BESIDE:-window,agent-test,frame-test},
[[ $beside =~ ^,(none|window(,agent-test)?(,frame-test)?),$ ]] || { echo "no such tests beside the walk: $beside" >&2; exit 1; }
if [[ $beside == *,window,* ]]; then
  # the page's process killed once the page has loaded: the window must come
  # back by itself (tauri/src/webprocess.rs), not stay a blank one
  SMOKE_WEB_PROCESS_ENDS=1 run_case smoke 180 1280x800
  grep -qF 'smoke: the page came back after its web process ended' "$ui_logs/smoke.log"
  grep -qF 'web process terminated: Crashed' "$ui_logs/smoke.log"
  # a worker goes by the window's policy (tauri/src/policy.rs)
  grep -qF 'tried what the policy forbids: refused, refused' "$ui_logs/smoke.log"
  # and the same for a page that stops answering while its process lives
  SMOKE_WEB_PROCESS_HANGS=1 run_case smoke 180 1280x800
  grep -qF 'web process: the page has not answered for 20 s' "$ui_logs/smoke.log"
  grep -qF 'smoke: the page came back after its web process hung' "$ui_logs/smoke.log"
  # what a locked app answers, every call: seconds, so before the walk
  run_case door-test 120 1280x800
  grep -qF 'calls, a locked app gave nothing away' "$ui_logs/door-test.log"
  # and what a TV answers: its own page alone (tauri/src/tvtest.rs)
  run_case tv-test 120 1280x800
  grep -qF 'calls refused, a TV answers its own page alone' "$ui_logs/tv-test.log"
  # and the window of a Wi-Fi's own page, a hostile one (tauri/src/signintest.rs)
  run_case signin-test 150 1280x800
  grep -qF 'the page got nothing of the app or this computer, and nothing is left of it' "$ui_logs/signin-test.log"
fi
# phones' kinds of video for Photos' walk, index first as Photos keeps them
samples=$ui_root/samples
bash "$(dirname "$0")/../tests/photos/samples.sh" ffmpeg "$samples"
ffmpeg -hide_banner -loglevel error -i "$samples/pixel-h264.mp4" -c copy -movflags +faststart "$samples/walk-pixel.mp4"
ffmpeg -hide_banner -loglevel error -i "$samples/iphone-hevc.mov" -c copy -movflags +faststart "$samples/walk-iphone.mov"
export WALK_VIDEO=$samples/walk-pixel.mp4 WALK_VIDEO_HEVC=$samples/walk-iphone.mov
# a sound for Files, as long as a song
ffmpeg -hide_banner -loglevel error -f lavfi -i sine=frequency=220:duration=240 -c:a aac -b:a 96k -movflags +faststart "$samples/walk-sound.m4a"
export WALK_SOUND=$samples/walk-sound.m4a
# a film as films come, for Movies' player (rewrapped by ffmpeg on the path)
bash "$(dirname "$0")/../tests/movies/walk-film.sh" ffmpeg "$samples/walk-film.mkv"
export WALK_MOVIE=$samples/walk-film.mkv
# the walk's computer is met over real ssh (tauri/src/walk_ssh.rs)
sshd=$(command -v sshd || echo /usr/sbin/sshd)
if [[ -x $sshd ]]; then
  export WALK_SSHD=$sshd
elif [[ -n ${CI:-} ]]; then
  echo "no ssh server for the walk's computer" >&2; exit 1
else
  echo "no ssh server: the walk's computer is a shell of this machine" >&2
fi
# Photos' buttons, keys and scroll bar by xdotool, read as core X events
GDK_CORE_DEVICE_EVENTS=1 WALK_PLAYER=apart run_case walk 1300 1400x900
[[ -z ${WALK_SSHD:-} ]] || ! grep -q '^walk: ComputerTerminalWay' "$ui_logs/walk.log" || grep -q 'way: ssh on ' "$ui_logs/walk.log"
grep -Eq '^walk: [0-9]+ screens, no errors$' "$ui_logs/walk.log"
if [[ -z ${WALK_SECTIONS:-} || ,$WALK_SECTIONS, == *,movies,* ]]; then
  WALK_PLAYER=only WALK_SECTIONS=movies run_case walk 600 1400x900 walk-player
  grep -Eq '^walk: [0-9]+ screens, no errors$' "$ui_logs/walk-player.log"
fi
grep -qF 'title bar: "appmenu:close" set to ":minimize,maximize,close"' "$ui_logs/walk.log"
if [[ $beside == *,agent-test,* ]]; then
  run_case agent-test 950 1280x800
  grep -qF 'agent test: Developer settings from end to end, every step held' "$ui_logs/agent-test.log"
fi
if [[ $beside == *,frame-test,* ]]; then
  # hostile mail in the real window, clicked by xdotool; GTK reads its clicks
  # as core X events (app/package.nix, app-mail-frame)
  GDK_CORE_DEVICE_EVENTS=1 run_case frame-test 300 1280x800
fi
