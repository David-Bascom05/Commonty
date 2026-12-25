# The kit's icons in the app's own engine (WebKitGTK) under a compositor, at
# whole and fractional scales: one in a layer of its own, off the pixel grid,
# is drawn as the page draws it. It once had a line at its right or below.
#   icon-lines.sh <this folder> <app/web>
# needs sway, grim and a python3 with gi (WebKit2 4.1) and PIL
set -eu
here=$1 web=$2 at=$PWD/icon-lines
mkdir -p "$at/served"
cp -r "$web/shared/kit" "$here/icon-lines.html" "$here/icon-lines.js" "$at/served/"
port=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
python3 -m http.server "$port" --bind 127.0.0.1 --directory "$at/served" > "$at/server.log" 2>&1 &
server=$!
trap 'kill $server' EXIT
for _ in $(seq 100); do python3 -c "import socket; socket.create_connection(('127.0.0.1', $port), 1)" 2> /dev/null && break; sleep 0.1; done

# no GPU and no user namespaces for WebKit's own sandbox in a build
export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe
export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman GDK_BACKEND=wayland
unset DISPLAY WAYLAND_DISPLAY http_proxy https_proxy HTTP_PROXY HTTPS_PROXY all_proxy ALL_PROXY

# at <scale>: the page full screen on an output of that scale, and the look at it
# (2940 and 1680 divide by every scale, so nothing is stretched)
at() {
  d=$at/$1
  mkdir -p "$d"
  # a socket's path has room for about 100 characters
  XDG_RUNTIME_DIR=$(mktemp -d /tmp/lines.XXXXXX)
  export XDG_RUNTIME_DIR HOME=$d
  cat > "$d/config" <<END
output HEADLESS-1 mode 2940x1680 scale $1
default_border none
exec python3 "$here/icon-lines.py" window http://127.0.0.1:$port/icon-lines.html "$d/ready" > "$d/window.log" 2>&1
END
  sway --unsupported-gpu -c "$d/config" > "$d/sway.log" 2>&1 &
  sway=$!
  said=2
  for _ in $(seq 60); do
    kill -0 $sway 2> /dev/null || break
    if [ -s "$d/ready" ]; then
      WAYLAND_DISPLAY=$(basename "$(find "$XDG_RUNTIME_DIR" -name 'wayland-?' | head -1)") grim "$d/now.png"
      if [ -f "$d/was.png" ]; then
        said=0
        python3 "$here/icon-lines.py" look "$d/now.png" "$d/was.png" "$1" || said=$?
        [ $said = 2 ] || break
      fi
      mv "$d/now.png" "$d/was.png"
    fi
    sleep 0.2
  done
  kill $sway 2> /dev/null || true
  wait $sway 2> /dev/null || true
  rm -rf "$XDG_RUNTIME_DIR"
  if [ $said = 2 ]; then
    echo "scale $1: never drawn"
    tail -n 20 "$d/sway.log" "$d/window.log"
  fi
  return $said
}

runs=
for scale in 1 1.25 1.5 1.75 2; do
  at $scale &
  runs="$runs $!"
done
bad=0
for run in $runs; do wait "$run" || bad=1; done
exit $bad
