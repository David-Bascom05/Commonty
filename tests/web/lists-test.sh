# Long lists in a real Chromium (the engine of Android's WebView and Windows'
# WebView2): only the rows near the view are laid out, and all of them are
# there to find, to focus and to scroll to (app/web/kit/rows.js).
# And what is done in Files, over a made-up device (files-test.js).
#   lists-test.sh <this folder> <app/web> <chromium> <tests/photos/serve.py>
set -eu
here=$1 web=$2 chromium=$3 serve=$4
export HOME=$PWD/home
mkdir -p "$HOME"
cp -r "$web" served
chmod -R u+w served
cp "$here/lists-test.js" "$here/files-test.js" served/
cp served/index.html index.html
server="" browser=""
trap 'kill $browser $server 2>/dev/null || true' EXIT
# a computer's window, and a phone's
for run in lists-test:1280,800 lists-test:500,900 files-test:1280,800; do
  size=${run#*:}
  sed 's#<script type="module" src="app.js">#<script src="'"${run%:*}"'.js"></script>&#' index.html > served/index.html
  grep -q "${run%:*}.js" served/index.html
  # the parts no first screen needs (kit/late.js) come late in one of the runs, as they do on a slow machine
  [ "${run%:*}" != files-test ] || sed -i 's#^  import("./kit/late.js");#  setTimeout(() => import("./kit/late.js"), 1000);#' served/app.js
  [ "${run%:*}" != files-test ] || grep -q 'setTimeout(() => import("./kit/late.js")' served/app.js
  rm -f results.json
  python3 "$serve" served 8773 "$PWD/results.json" &
  server=$!
  for _ in $(seq 100); do curl -sf -o /dev/null http://127.0.0.1:8773/index.html && break; sleep 0.1; done
  "$chromium" --headless=new --no-sandbox --disable-gpu --disable-dev-shm-usage --no-first-run --window-size="$size" \
    --user-data-dir="$HOME/profile-$run" --enable-logging=stderr --v=0 http://127.0.0.1:8773/index.html > chromium.log 2>&1 &
  browser=$!
  # as long as the page says it goes on (its AT lines): twenty thousand rows take
  # 45 s on an idle machine and four times that beside a build. Three minutes
  # without a word, or the browser gone, and it is given up
  said=0 since=$SECONDS
  while [ ! -f results.json ]; do
    now=$(grep -c '"AT ' chromium.log || true)
    [ "$now" = "$said" ] || { said=$now; since=$SECONDS; }
    if [ $((SECONDS - since)) -ge "${QUIET:-180}" ] || ! kill -0 $browser 2>/dev/null; then
      { grep -E 'CONSOLE|Uncaught' chromium.log | tail -20; tail -30 chromium.log; echo "no results from the page (${run%:*}, $size); it was last at: $(grep -o '"AT [^"]*' chromium.log | tail -1)"; } >&2
      exit 1
    fi
    sleep 0.1
  done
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
