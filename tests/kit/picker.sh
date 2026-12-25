# The kit's picker in a real Chromium, in the smallest window and on a phone
# (picker-test.js).
#   picker.sh <this folder> <app/web> <chromium> <tests/photos/serve.py>
set -eu
here=$1 web=$2 chromium=$3 serve=$4
export HOME=$PWD/home
mkdir -p "$HOME"
cp -r "$web" served
chmod -R u+w served
cp "$here/picker-test.js" served/
echo '<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="kit/kit.css"><div id="view"></div><script type="module" src="picker-test.js"></script>' > served/picker.html
# a window of exactly this size, whatever the browser takes for itself
cat > served/window.html <<'HTML'
<!doctype html><iframe style="border:0"></iframe><script>
const f = document.querySelector("iframe"), [w, h] = location.search.slice(1).split(",");
f.width = w; f.height = h; f.src = "picker.html";
addEventListener("message", (e) => fetch("/results", { method: "POST", body: JSON.stringify(e.data) }));
</script>
HTML
server='' browser=''
trap 'kill $browser $server 2>/dev/null || true' EXIT
for size in 900,600 500,900; do
  rm -f results.json
  python3 "$serve" served 8774 "$PWD/results.json" &
  server=$!
  for _ in $(seq 100); do curl -sf -o /dev/null http://127.0.0.1:8774/picker.html && break; sleep 0.1; done
  "$chromium" --headless=new --no-sandbox --disable-gpu --disable-dev-shm-usage --no-first-run --window-size=1200,1100 \
    --user-data-dir="$HOME/profile-$size" --enable-logging=stderr --v=0 "http://127.0.0.1:8774/window.html?$size" > chromium.log 2>&1 &
  browser=$!
  for _ in $(seq 600); do [ -f results.json ] && break; sleep 0.1; done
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
