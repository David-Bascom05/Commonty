#!/usr/bin/env bash
# handapp.sh <bin dir> <library dir> <drive script> [files]: the real app in a hidden window on a library of its own, no sound, no network
S=/tmp/claude-0/s/831631675943/scratchpad; B=$S/$1 L=$S/$2 D=$3; H=$(mktemp -d $S/hand-home.XXXX); mkdir -p $H/{data,config,cache,state,run,tmp,etc} $L; chmod 700 $H/run
export HOME=$H XDG_DATA_HOME=$H/data XDG_CONFIG_HOME=$H/config XDG_CACHE_HOME=$H/cache XDG_STATE_HOME=$H/state XDG_RUNTIME_DIR=$H/run XDG_CONFIG_DIRS=$H/etc TMPDIR=$H/tmp GDK_BACKEND=x11 PULSE_SERVER=unix:/nonexistent GST_PLUGIN_FEATURE_RANK=fakeaudiosink:MAX WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe HANDRUN_DIR=$L
unset WAYLAND_DISPLAY WAYLAND_SOCKET DBUS_SESSION_BUS_ADDRESS; [ -n "$4" ] && export HANDRUN_FILES=$4
timeout 170 xvfb-run -a -s "-screen 0 1400x900x24" dbus-run-session -- bash -c "$B/commonty-app > $H/app.log 2>&1 & p=\$!; bash $D; kill \$p; wait \$p 2>/dev/null"
grep -vE "Gtk-WARNING|dconf|^\$" $H/app.log | tail -${TAIL:-15} | cut -c1-300; cp $H/app.log $S/hand-app.log; rm -rf $H
