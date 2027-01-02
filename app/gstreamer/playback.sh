#!/usr/bin/env bash
# The AppImage's libgstplayback.so: Ubuntu 24.04's, with one mend of upstream's
# (null-stream.patch, in GStreamer since 1.24.9). Without it a player that is
# closed can end the window's web process.
#   playback.sh install          builds it and puts it in the system's place,
#                                where the packaging takes it from
#   playback.sh check <AppImage> refuses a package that holds another one
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
version=1.24.2-1ubuntu0.9
from=https://launchpad.net/ubuntu/+archive/primary/+sourcefiles/gst-plugins-base1.0/$version
plugin=/usr/lib/x86_64-linux-gnu/gstreamer-1.0/libgstplayback.so
kept=${RUNNER_TEMP:-/tmp}/libgstplayback-mended.so

# its machine code: packaging strips a library and sets its search path
code() { objcopy -O binary --only-section=.text "$1" /dev/stdout | sha256sum | cut -d' ' -f1; }

case ${1:-} in
install)
  has=$(dpkg-query -W -f='${Version}' gstreamer1.0-plugins-base)
  [ "$has" = "$version" ] || {
    echo "Ubuntu's gstreamer1.0-plugins-base is $has now, the mended plugin is made from $version." >&2
    echo "Move the version and the two hashes in app/gstreamer/playback.sh, or drop the mend if that one has it." >&2
    exit 1
  }
  w=$(mktemp -d)
  cd "$w"
  curl -sSfL --retry 5 -o orig.tar.xz "$from/gst-plugins-base1.0_1.24.2.orig.tar.xz"
  curl -sSfL --retry 5 -o debian.tar.xz "$from/gst-plugins-base1.0_$version.debian.tar.xz"
  cp "$here/null-stream.patch" .
  sha256sum -c - <<'H'
282f1cc8065c9b62eb6a0a20fb9e8328f8e5296df2458b7236daa729c41ae769  orig.tar.xz
4f1e71bbadf403857186a8e5848284e4e376fc6508058d9de14de2ec2d403614  debian.tar.xz
6cbc34077604072100b243dbee04c36acc2a6d49dfbd10ab613eedb1b695ab5c  null-stream.patch
H
  mkdir src
  tar -xf orig.tar.xz -C src --strip-components=1
  tar -xf debian.tar.xz -C src
  cd src
  grep -vE '^(#|$)' debian/patches/series | while read -r p; do patch -s -p1 < "debian/patches/$p"; done
  patch -s -p3 < "$here/null-stream.patch"
  meson setup build --prefix=/usr --libdir=lib/x86_64-linux-gnu --buildtype=release --wrap-mode=nodownload \
    -Dauto_features=disabled -Dplayback=enabled > setup.log || { tail -40 setup.log >&2; exit 1; }
  ninja -C build gst/playback/libgstplayback.so > build.log || { tail -40 build.log >&2; exit 1; }
  cp build/gst/playback/libgstplayback.so "$kept"
  [ "$(code "$kept")" != "$(code "$plugin")" ] || { echo "the built plugin is Ubuntu's own" >&2; exit 1; }
  sudo install -m 644 "$kept" "$plugin"
  # it loads, and brings the element with the mend
  gst-inspect-1.0 decodebin3 | grep -F "$plugin" ;;
check)
  img=$(realpath "$2")
  cd "$(mktemp -d)"
  chmod +x "$img"
  "$img" --appimage-extract 'usr/lib/gstreamer-1.0/libgstplayback.so' > /dev/null
  [ "$(code squashfs-root/usr/lib/gstreamer-1.0/libgstplayback.so)" = "$(code "$kept")" ] \
    || { echo "the AppImage does not hold the mended libgstplayback.so" >&2; exit 1; }
  echo "the AppImage holds the mended libgstplayback.so" ;;
*) echo "playback.sh install | check <AppImage>" >&2; exit 2 ;;
esac
