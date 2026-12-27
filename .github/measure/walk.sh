#!/bin/bash
# walk.sh <name> <sections>  [env passes through]: one walk, as check-native-ui.sh runs it
S=/tmp/claude-0/s/347666315134/scratchpad; B=${APP:-/home/user/Commonty/target/debug/commonty-app}
c=$(mktemp -d -p /dev/shm w-$1-XXXX); v=$c/s; mkdir -p $c/{data,config,cache,state,run,tmp,etc/gtk-3.0} $v/{data,config,cache,state,run,tmp,etc}; chmod 700 $c/run $v/run
printf '[Settings]\ngtk-decoration-layout=appmenu:close\n' > $c/etc/gtk-3.0/settings.ini
export WALK_VIDEO=$S/samples/walk-pixel.mp4 WALK_VIDEO_HEVC=$S/samples/walk-iphone.mov WALK_MOVIE=$S/samples/walk-film.mkv WALK_SECTIONS=$2 PATH=/home/user/Commonty/target/debug:$PATH
e() { d=$1; shift; env -u WAYLAND_DISPLAY HOME=$d XDG_DATA_HOME=$d/data XDG_CONFIG_HOME=$d/config XDG_CACHE_HOME=$d/cache XDG_STATE_HOME=$d/state XDG_RUNTIME_DIR=$d/run XDG_CONFIG_DIRS=$d/etc TMPDIR=$d/tmp GDK_BACKEND=x11 "$@"; }
a=$(date +%s%N)
e $v timeout ${LIMIT:-1300} xvfb-run -a -s "-screen 0 1400x900x24 -dpi 96" dbus-run-session -- env HOME=$c XDG_DATA_HOME=$c/data XDG_CONFIG_HOME=$c/config XDG_CACHE_HOME=$c/cache XDG_CONFIG_DIRS=$c/etc XDG_STATE_HOME=$c/state XDG_RUNTIME_DIR=$c/run TMPDIR=$c/tmp PULSE_SERVER=unix:/nonexistent GST_PLUGIN_FEATURE_RANK=fakeaudiosink:MAX WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 WEBKIT_DISABLE_DMABUF_RENDERER=1 LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe $B --walk > $S/logs/$1.log 2>&1; r=$?
echo "$1: status $r, $(( ($(date +%s%N)-a)/1000000000 )) s; $(grep -a '^walk: .*\(screens\|did not show\|the page:\|stopped\|never\)' $S/logs/$1.log | head -${SHOW:-15})"
awk -v r="$c" 'index($2,r"/")==1{print $2}' /proc/self/mounts | while read m; do fusermount3 -uz $m; done; rm -rf $c; exit $r
