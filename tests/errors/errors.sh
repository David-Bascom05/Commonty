# Every error the app shows can be copied, and nothing a person wrote is in
# what is copied: the app's own page in a real browser over an app whose
# every command fails (engine.js, errors-test.js).
#   errors.sh <this folder> <app/web> <chromium>
set -eu
here=$1 web=$2 chromium=$3
export HOME=$PWD/home
mkdir -p "$HOME"
cp -r "$web" served
chmod -R u+w served
cp "$here/engine.js" "$here/errors-test.js" served/
sed 's|<head>|<head><script src="engine.js"></script>|; s|</body>|<script type="module" src="errors-test.js"></script></body>|' served/index.html > served/errors.html
port=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
python3 -m http.server "$port" --bind 127.0.0.1 --directory served > server.log 2>&1 &
server=$!
trap 'kill $server' EXIT
for _ in $(seq 100); do curl -sf -o /dev/null "http://127.0.0.1:$port/errors.html" && break; sleep 0.1; done
# the page's clock runs ahead whenever it only waits, until the test is done
"$chromium" --headless=new --no-sandbox --disable-gpu --disable-dev-shm-usage --no-first-run --window-size=1180,900 \
  --user-data-dir="$HOME/profile" --virtual-time-budget=600000 --dump-dom "http://127.0.0.1:$port/errors.html" > page.html 2> browser.log || { tail -n 30 browser.log; exit 1; }
python3 - <<'PY'
import html, re, sys
m = re.search(r'<html[^>]* data-done="([^"]*)"', open("page.html").read())
said = html.unescape(m.group(1)) if m else "the page never said it was done"
print(said)
sys.exit(not said.startswith("ERRORS OK"))
PY
