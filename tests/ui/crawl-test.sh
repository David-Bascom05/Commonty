# The crawl of the screens (crawl.js) in a real browser.
#   crawl-test.sh <this folder> <app/web> <chromium>
set -eu
here=$1 web=$2 chromium=$3
export HOME=$PWD/home
mkdir -p "$HOME" served
cp -r "$web"/kit "$web"/fonts "$web"/screens "$web"/app.css served/
chmod -R u+w served
cp "$here"/crawl.html "$here"/crawl.js "$here"/crawl-apps.js served/
python3 -m http.server -d served -b 127.0.0.1 8772 > server.log 2>&1 &
server=$!
trap 'kill $server' EXIT
for _ in $(seq 100); do curl -sf -o /dev/null http://127.0.0.1:8772/crawl.html && break; sleep 0.1; done
"$chromium" --headless=new --no-sandbox --disable-gpu --disable-dev-shm-usage --no-first-run --mute-audio \
  --user-data-dir="$HOME/profile" --enable-logging=stderr --v=0 --virtual-time-budget=15000 \
  --dump-dom http://127.0.0.1:8772/crawl.html > page.html 2> console.log || { echo "chromium ended with $?"; cat console.log server.log; exit 1; }
sed -n '/<pre id="out">/,/<\/pre>/p' page.html | sed 's/<[^>]*>//g'
grep -q 'CRAWL OK' page.html || { grep CONSOLE console.log || true; exit 1; }
