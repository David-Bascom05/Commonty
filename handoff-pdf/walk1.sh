#!/bin/bash
. /tmp/claude-0/s/717318220318/scratchpad/nolive.sh
# one section of the walk, isolated: walk1.sh <binary> <section> <log>
B=$1; SEC=$2; LOG=$3; D=$(mktemp -d -p /dev/shm); mkdir -p $D/{data,config,cache,state,run,tmp,etc/gtk-3.0}; chmod 700 $D/run
printf '[Settings]\ngtk-decoration-layout=appmenu:close\n' > $D/etc/gtk-3.0/settings.ini
env -u WAYLAND_DISPLAY HOME=$D XDG_DATA_HOME=$D/data XDG_CONFIG_HOME=$D/config XDG_CACHE_HOME=$D/cache XDG_CONFIG_DIRS=$D/etc XDG_STATE_HOME=$D/state XDG_RUNTIME_DIR=$D/run TMPDIR=$D/tmp GDK_BACKEND=x11 PULSE_SERVER=unix:/nonexistent GST_PLUGIN_FEATURE_RANK=fakeaudiosink:MAX WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 WEBKIT_DISABLE_DMABUF_RENDERER=1 LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe WALK_SECTIONS=$SEC timeout 900 xvfb-run -a -s "-screen 0 1600x1000x24 -dpi 96" dbus-run-session -- $B --walk >$LOG 2>&1
echo "walk $SEC rc=$?" | tee -a $LOG; rm -rf $D
