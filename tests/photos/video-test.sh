# Photos' player in a real Chromium (the engine of Android's WebView and
# Windows' WebView2): each phone-like sample plays at full size from its
# first fragments and seeks near its end, or says it cannot play here. A
# sample that does neither fails, as does a Pixel H.264 sample that does
# not play.
#   video-test.sh <this folder> <app/web> <chromium> <ffmpeg>
set -eu
here=$1 web=$2 chromium=$3 ff=$4
export HOME=$PWD/home
mkdir -p "$HOME"
cp -r "$web" served
chmod -R u+w served
cp "$here/video-test.html" "$here/video-test.js" served/
bash "$here/samples.sh" "$ff" served/samples
python3 "$here/serve.py" served 8772 "$PWD/results.json" &
server=$!
trap 'kill $server 2>/dev/null' EXIT
for _ in $(seq 100); do curl -sf -o /dev/null http://127.0.0.1:8772/video-test.html && break; sleep 0.1; done
"$chromium" --headless=new --no-sandbox --disable-gpu --disable-dev-shm-usage --mute-audio --no-first-run \
  --autoplay-policy=no-user-gesture-required --user-data-dir="$HOME/profile" --enable-logging=stderr --v=0 \
  "http://127.0.0.1:8772/video-test.html?s=pixel-h264.mp4,iphone-hevc.mov,sound-only.m4a" > chromium.log 2>&1 &
browser=$!
for _ in $(seq 1200); do [ -f results.json ] && break; sleep 0.1; done
kill $browser 2>/dev/null || true
[ -f results.json ] || { tail -30 chromium.log; echo "no results from the page" >&2; exit 1; }
cat results.json; echo
python3 - results.json <<'PY'
import json, sys
r = json.load(open(sys.argv[1]))
bad = []
for name, x in r.items():
    if x.get("timeout"): bad.append(f"{name}: neither played nor said why")
    elif x["cannot"] is None and not x.get("seek"): bad.append(f"{name}: played but did not seek")
    elif x["cannot"] is None and x["started"] > 300: bad.append(f"{name}: started in {x['started']} ms")
pixel = r["pixel-h264.mp4"]
if pixel["cannot"] is not None: bad.append(f"pixel-h264.mp4 did not play: {pixel['cannot']}")
elif (pixel["width"], pixel["height"]) != (720, 1280): bad.append(f"pixel-h264.mp4 at {pixel['width']}x{pixel['height']}, not turned upright")
if r["sound-only.m4a"]["cannot"] is None: bad.append("a file with no picture played")
for b in bad: print(b, file=sys.stderr)
sys.exit(1 if bad else 0)
PY
