# The UI kit's parts in a real browser: the gallery draws with no error, no
# warning and nothing the content policy refuses, and each part does what it
# says (gallery-test.js).
#   gallery-test.sh <this folder> <app/web> <chromium>
set -eu
here=$1 web=$2 chromium=$3
export HOME=$PWD/home
mkdir -p "$HOME"
cp -r "$web" served
chmod -R u+w served
cp "$here/gallery.html" "$here/gallery.css" "$here/gallery.js" "$here/gallery-test.js" served/
port=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
python3 -m http.server "$port" --bind 127.0.0.1 --directory served >> server.log 2>&1 &
server=$!
trap 'kill $server' EXIT
for _ in $(seq 100); do curl -sf -o /dev/null "http://127.0.0.1:$port/gallery.html" && break; sleep 0.1; done

# show <query> <name>: the page left open until it says it is done, which it
# does by asking for gallery.css?done=<what it has to say> (the server's log)
show() {
  "$chromium" --headless=new --no-sandbox --disable-gpu --disable-dev-shm-usage --no-first-run --window-size=1180,900 \
    --user-data-dir="$HOME/profile-$2" --enable-logging=stderr --v=0 "http://127.0.0.1:$port/gallery.html?$1" > "$2.log" 2>&1 &
  browser=$!
  for _ in $(seq 300); do grep -q 'gallery.css?done=' server.log && break; kill -0 $browser 2>/dev/null || break; sleep 0.1; done
  kill $browser 2>/dev/null || true
  wait $browser 2>/dev/null || true
  python3 - server.log > "$2" <<'PY'
import re, sys, urllib.parse
m = re.search(r"gallery\.css\?done=(\S*) HTTP", open(sys.argv[1]).read())
print(urllib.parse.unquote(m.group(1)) if m else "the page never said it was done")
PY
  : > server.log
  cat "$2"
  if grep -q 'never said' "$2"; then tail -30 "$2.log"; exit 1; fi
  # Chromium's guess about a machine with no network is not the page's
  if grep -av 'Slow network is detected' "$2.log" | grep -aE 'CONSOLE|Refused to|Content Security Policy|Uncaught'; then
    echo "$2: the page complained" >&2
    exit 1
  fi
}
show "" gallery
grep -qx drawn gallery
show test results
grep -q '^all passed' results
