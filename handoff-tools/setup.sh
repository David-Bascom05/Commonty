set -e
rm -f /usr/zz
printf '#!/bin/sh\nexec "$@"\n' > /usr/local/bin/sudo.fake
python3 - <<'P'
import sys; sys.path.insert(0,'.github')
import no_live as n
t=n.lines(n.hosts(n.FLEET.read_text()))
open('/etc/hosts','a').write('\n'+t)
print('left:', n.reached(n.hosts(n.FLEET.read_text())))
P
export DEBIAN_FRONTEND=noninteractive
timeout 200 apt-get update -qq 2>&1 | tail -3
timeout 420 apt-get install -y -qq --no-install-recommends libwebkit2gtk-4.1-dev libgtk-3-dev libasound2-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libpipewire-0.3-dev libclang-dev clang cmake nasm pkg-config protobuf-compiler \
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav gstreamer1.0-gl gstreamer1.0-x gstreamer1.0-tools xdotool xauth xvfb dbus dbus-x11 mkvtoolnix openssh-client openssh-server fonts-dejavu gdb imagemagick 2>&1 | tail -4
pkg-config --modversion webkit2gtk-4.1 gstreamer-1.0
