# Photos' videos on a Linux with nothing for them installed (a fresh
# ubuntu:24.04): the .deb brings its decoders through its dependencies, the
# AppImage carries them. Each plays a Pixel's H.264 and an iPhone's HEVC
# sample in the app's own walk, within 300 ms.
#   clean-linux-video.sh deb|appimage <the package> <samples folder>
# Run inside the container as root; the samples are made outside it, so no
# ffmpeg of the test's own is there to help.
set -eu
kind=$1 pkg=$2 samples=$3
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
# what any desktop has, and nothing for video: the walk's screen and bus
apt-get install -y -qq xvfb xauth dbus git ca-certificates > /dev/null
if dpkg -l | grep -E '^ii +(gstreamer1.0-libav|gstreamer1.0-plugins-good|libavcodec)' ; then
  echo "the system had video decoders before the app came" >&2; exit 1
fi
case $kind in
  deb)
    apt-get install -y -qq "$pkg" > /dev/null
    app=$(dpkg -L commonty | grep -E '/bin/commonty-app$' | head -1)
    # every program and library the package installs finds what it links
    # through the package's dependencies alone
    missing=$(dpkg -L commonty | while read -r f; do
      [ -f "$f" ] && ldd "$f" 2>/dev/null | sed -n "s|^\s*\(\S*\) => not found|$f: \1|p"; true
    done)
    [ -z "$missing" ] || { echo "the .deb does not depend on what these link:" >&2; echo "$missing" >&2; exit 1; }
    # words while speaking: the library is where the app looks, with its licences (the loop above says that it finds what it links)
    for f in lib/commonty/libcommonty_listen.so share/doc/commonty/onnxruntime-LICENSE.txt share/doc/commonty/onnxruntime-ThirdPartyNotices.txt; do
      [ -s "/usr/$f" ] || { echo "the .deb lacks $f" >&2; exit 1; }
    done
    # opened when Dictation types on X11, linked by nothing: ldd does not see it
    ldconfig -p | grep -q 'libXtst\.so\.6 ' || { echo "the .deb does not bring libXtst.so.6" >&2; exit 1; }
    dpkg -l gstreamer1.0-libav gstreamer1.0-plugins-good | grep '^ii' ;;
  appimage)
    # what AppImages leave to the system (linuxdeploy's excludelist), which
    # every desktop has and a bare container does not
    apt-get install -y -qq libegl1 libasound2t64 libfontconfig1 libfribidi0 \
      libharfbuzz0b libjack-jackd2-0 libpipewire-0.3-0t64 libusb-1.0-0 > /dev/null
    cp "$pkg" /tmp/app.AppImage && chmod +x /tmp/app.AppImage
    (cd /tmp && ./app.AppImage --appimage-extract 'usr/lib/commonty/*' > /dev/null && ldd squashfs-root/usr/lib/commonty/libcommonty_listen.so > listen.ldd && ! grep 'not found' listen.ldd) \
      || { echo "the AppImage's library for words while speaking is not there or does not load" >&2; exit 1; }
    # opened when Dictation types on X11: beside the libraries the app itself finds
    (cd /tmp && ./app.AppImage --appimage-extract usr/lib/libXtst.so.6 > /dev/null && [ -s squashfs-root/usr/lib/libXtst.so.6 ]) \
      || { echo "the AppImage lacks libXtst.so.6" >&2; exit 1; }
    export APPIMAGE_EXTRACT_AND_RUN=1
    app=/tmp/app.AppImage ;;
esac
useradd -m walker
# the package is one for members: it has the live services' addresses, which
# only builds and runs for tests are refused (tauri/src/smoke.rs)
su walker -c "cd ~ && APPIMAGE_EXTRACT_AND_RUN=${APPIMAGE_EXTRACT_AND_RUN:-} $app --audit"
# Movies' player has no film here (WALK_MOVIE): its steps, between the
# Photos video's and HEVC's, would each wait out their time and the walk
# could end before HEVC
export WALK_VIDEO=$samples/walk-pixel.mp4 WALK_VIDEO_HEVC=$samples/walk-iphone.mov WALK_UNTIL=VideoCannot WALK_SKIP=Movies,Player
su walker -c "cd ~ && WALK_VIDEO=$WALK_VIDEO WALK_VIDEO_HEVC=$WALK_VIDEO_HEVC WALK_UNTIL=$WALK_UNTIL WALK_SKIP=$WALK_SKIP APPIMAGE_EXTRACT_AND_RUN=${APPIMAGE_EXTRACT_AND_RUN:-} \
  timeout 900 xvfb-run -a -s '-screen 0 1400x900x24' dbus-run-session -- $app --walk" > walk.log 2>&1 || true
grep -E '^walk:   (did not hold: )?(video|HEVC|seek)' walk.log || { tail -40 walk.log; exit 1; }
ok() { grep -Eq "$1" walk.log || { echo "$2" >&2; tail -40 walk.log; exit 1; }; }
ok '^walk:   video starts ([0-9]|[1-9][0-9]|[12][0-9][0-9]) ms' "the Pixel H.264 sample did not start within 300 ms"
ok '^walk:   HEVC starts ([0-9]|[1-9][0-9]|[12][0-9][0-9]) ms' "the iPhone HEVC sample did not start within 300 ms"
ok '^walk:   seek [0-9]+ ms' "the Pixel sample did not seek"
echo "$kind: both play"
