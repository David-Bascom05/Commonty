# Long lists in a real Chromium (the engine of Android's WebView and Windows'
# WebView2): only the rows near the view are laid out, and all of them are
# there to find, to focus and to scroll to (app/web/shared/kit/rows.js).
#   lists-test.sh <this folder> <app/web> <chromium> <tests/photos/serve.py>
set -eu
here=$1 web=$2 chromium=$3 serve=$4
export HOME=$PWD/home
mkdir -p "$HOME"
cp -r "$web" served
chmod -R u+w served
cp "$here/lists-test.js" served/
sed -i 's#<script type="module" src="app.js">#<script src="lists-test.js"></script>&#' served/index.html
grep -q lists-test.js served/index.html
server='' browser=''
trap 'kill $browser $server 2>/dev/null || true' EXIT
# a computer's window, and a phone's
for size in 1280,800 500,900; do
  rm -f results.json
  python3 "$serve" served 8773 "$PWD/results.json" &
  server=$!
  for _ in $(seq 100); do curl -sf -o /dev/null http://127.0.0.1:8773/index.html && break; sleep 0.1; done
  "$chromium" --headless=new --no-sandbox --disable-gpu --disable-dev-shm-usage --no-first-run --window-size=$size \
    --user-data-dir="$HOME/profile-$size" --enable-logging=stderr --v=0 http://127.0.0.1:8773/index.html > chromium.log 2>&1 &
  browser=$!
  for _ in $(seq 1800); do [ -f results.json ] && break; sleep 0.1; done
  [ -f results.json ] || { tail -30 chromium.log; echo "no results from the page" >&2; exit 1; }
  python3 - results.json <<'PY'
import json, sys
r = json.load(open(sys.argv[1]))
for what, n in r["said"].items(): print(f"{what}: {n}")
for b in r["bad"]: print(b, file=sys.stderr)
sys.exit(1 if r["bad"] else 0)
PY
  kill $browser $server
  wait $browser $server 2>/dev/null || true
done
