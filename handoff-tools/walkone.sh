# walkone.sh <binary> <name> <until>: the player's steps in a hidden window with its compositor, no sound
S=/tmp/claude-0/s/831631675943/scratchpad; d=$(mktemp -d); mkdir -p $d/{data,config,cache,state,run,tmp,etc}; chmod 700 $d/run
[ -f $S/walk-film.mkv ] || bash /home/user/Commonty/tests/movies/walk-film.sh ffmpeg $S/walk-film.mkv
skip=$(python3 -c "import sys;sys.dont_write_bytecode=True;sys.path.insert(0,'/home/user/Commonty/tests/movies');import jumps;print(jumps.SKIP)"); [ -n "$KEEP" ] && skip=$(echo $skip | tr , "\n" | grep -vE "$KEEP" | paste -sd,)
env HOME=$d XDG_DATA_HOME=$d/data XDG_CONFIG_HOME=$d/config XDG_CACHE_HOME=$d/cache XDG_STATE_HOME=$d/state XDG_RUNTIME_DIR=$d/run XDG_CONFIG_DIRS=$d/etc TMPDIR=$d/tmp GDK_BACKEND=x11 PULSE_SERVER=unix:/nonexistent GST_PLUGIN_FEATURE_RANK=fakeaudiosink:MAX WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe \
 $EXTRA WALK_VIDEO=$S/samples/walk-pixel.mp4 WALK_VIDEO_HEVC=$S/samples/walk-iphone.mov WALK_MOVIE=$S/walk-film.mkv WALK_SECTIONS=movies WALK_SKIP="$skip,$MORE_SKIP" WALK_UNTIL=$3 timeout ${LIMIT:-500} xvfb-run -a -s "-screen 0 ${SIZE:-1400x900}x24 -dpi 96" dbus-run-session -- $1 --walk > $S/$2.log 2>&1
echo "exit $?" >> $S/$2.log; rm -rf $d
