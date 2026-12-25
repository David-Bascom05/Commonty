# A page's scroll bar in the app's own engine (WebKitGTK) under a compositor:
# where its end moves (kit.css, .c-bar-ends) the bar is drawn once, in its new
# place, and the page is not styled again for it. Chromium shows neither.
#   bar-end.sh <this folder> <app/web>
# needs sway, grim and a python3 with gi (WebKit2 4.1) and PIL
set -eu
here=$1 web=$2 at=$PWD/bar-end
mkdir -p "$at/served"
cp -r "$web/kit" "$here/bar-end.html" "$here/bar-end.js" "$at/served/"
port=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
python3 -m http.server "$port" --bind 127.0.0.1 --directory "$at/served" > "$at/server.log" 2>&1 &
server=$!
sway=
XDG_RUNTIME_DIR=$(mktemp -d /tmp/bar.XXXXXX)
trap 'kill $server $sway 2> /dev/null; rm -rf "$XDG_RUNTIME_DIR"' EXIT
for _ in $(seq 100); do python3 -c "import socket; socket.create_connection(('127.0.0.1', $port), 1)" 2> /dev/null && break; sleep 0.1; done

# no GPU and no user namespaces for WebKit's own sandbox in a build
export XDG_RUNTIME_DIR HOME=$at WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe
export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman GDK_BACKEND=wayland
unset DISPLAY WAYLAND_DISPLAY http_proxy https_proxy HTTP_PROXY HTTPS_PROXY all_proxy ALL_PROXY
cat > "$at/config" <<END
output HEADLESS-1 mode 1000x700
default_border none
exec python3 "$here/icon-lines.py" window http://127.0.0.1:$port/bar-end.html "$at/ready" > "$at/window.log" 2>&1
END
sway --unsupported-gpu -c "$at/config" > "$at/sway.log" 2>&1 &
sway=$!
for _ in $(seq 300); do
  [ -s "$at/ready" ] && break
  kill -0 $sway 2> /dev/null || break
  sleep 0.2
done
if ! [ -s "$at/ready" ]; then
  echo "never drawn"
  tail -n 20 "$at/sway.log" "$at/window.log"
  exit 1
fi
WAYLAND_DISPLAY=$(basename "$(find "$XDG_RUNTIME_DIR" -name 'wayland-?' | head -1)") grim "$at/now.png"
python3 "$here/bar-end.py" "$at/now.png" "$at/ready"
