# Photos' player in a real Chromium (the engine of Android's WebView and
# Windows' WebView2): each phone-like sample plays at full size from its
# first fragments and seeks near its end, or says it cannot play here. A
# sample that does neither fails, as does a Pixel H.264 sample that does
# not play. How fast it starts is held to counts that do not depend on the
# machine (requests, bytes and parts before the first picture:
# video-check.py), with the time printed beside a bare video element; two
# deliberately slower players must fail those counts. A sample plays too when
# its bytes come before the window has opened their source.
#   video-test.sh <this folder> <app/web> <chromium> <ffmpeg>
set -eu
here=$1 web=$2 chromium=$3 ff=$4
export HOME=$PWD/home
mkdir -p "$HOME"
cp -r "$web" served
chmod -R u+w served
cp "$here/video-test.html" "$here/video-test.js" served/
bash "$here/samples.sh" "$ff" served/samples
# one run of the page: the player (video.js or a copy of it), the samples, the results file
run() {
  player=$1 samples=$2 out=$3 more=${4:-}
  rm -f "$out"
  python3 "$here/serve.py" served 8772 "$PWD/$out" &
  server=$!
  for _ in $(seq 100); do curl -sf -o /dev/null http://127.0.0.1:8772/video-test.html && break; sleep 0.1; done
  "$chromium" --headless=new --no-sandbox --disable-gpu --disable-dev-shm-usage --mute-audio --no-first-run \
    --autoplay-policy=no-user-gesture-required --user-data-dir="$HOME/profile-$out" --enable-logging=stderr --v=0 \
    "http://127.0.0.1:8772/video-test.html?player=$player&s=$samples$more" > "chromium-$out.log" 2>&1 &
  browser=$!
  for _ in $(seq 1200); do [ -f "$out" ] && break; sleep 0.1; done
  kill $browser 2>/dev/null || true
  kill $server 2>/dev/null || true
  wait $server 2>/dev/null || true
  [ -f "$out" ] || { tail -30 "chromium-$out.log"; echo "no results from the page" >&2; exit 1; }
}
trap 'kill $server 2>/dev/null || true' EXIT

run video.js pixel-h264.mp4,iphone-hevc.mov,sound-only.m4a results.json
cat results.json | python3 -c 'import json,sys; r=json.load(sys.stdin); [x.pop("log", None) for x in r.values()]; print(json.dumps(r))'
# how it starts: counts, not a clock (video-check.py), with the time printed beside a bare video element
python3 "$here/video-check.py" results.json served/samples

run video.js pixel-h264.mp4 late.json "&late"
python3 - late.json <<'PY'
import json, sys
x = json.load(open(sys.argv[1]))["pixel-h264.mp4"]
if x.get("timeout") or x["cannot"] is not None or not x.get("seek"): sys.exit(f"bytes before the source is open: {x}")
print("plays when its bytes come before its source is open")
PY

# the limits bite: players made slower on purpose are found slower. One has a round trip more before
# every range; the other reads the whole file in its first request
web=served/screens/photos
python3 - "$web/video.js" "$web/video-roundtrip.js" "$web/video-whole.js" <<'PY'
import sys
src = open(sys.argv[1]).read()
a = "    return fetch(url, { headers: { Range: `bytes=${at}-${Math.min(at + CHUNK, next) - 1}` } }).then(taken);"
assert a in src
open(sys.argv[2], "w").write(src.replace(a, "    return fetch(url, { method: \"HEAD\" }).then(() => fetch(url, { headers: { Range: `bytes=${at}-${Math.min(at + CHUNK, next) - 1}` } })).then(taken);"))
b = "let first = (early.get(url) ?? Promise.resolve(null)).then((got) => got ?? range(0));"
assert b in src
open(sys.argv[3], "w").write(src.replace(b, "let first = fetch(url, { headers: { Range: \"bytes=0-\" } }).then(taken);"))
PY
for slow in video-roundtrip.js video-whole.js; do
  run "$slow" pixel-h264.mp4 "slow-$slow.json"
  python3 "$here/video-check.py" "slow-$slow.json" served/samples --expect-slow
done

python3 - results.json <<'PY'
import json, sys
r = json.load(open(sys.argv[1]))
bad = []
for name, x in r.items():
    if x.get("timeout"): bad.append(f"{name}: neither played nor said why")
    elif x["cannot"] is None and not x.get("seek"): bad.append(f"{name}: played but did not seek")
pixel = r["pixel-h264.mp4"]
if pixel["cannot"] is not None: bad.append(f"pixel-h264.mp4 did not play: {pixel['cannot']}")
elif (pixel["width"], pixel["height"]) != (720, 1280): bad.append(f"pixel-h264.mp4 at {pixel['width']}x{pixel['height']}, not turned upright")
if r["sound-only.m4a"]["cannot"] is None: bad.append("a file with no picture played")
for b in bad: print(b, file=sys.stderr)
sys.exit(1 if bad else 0)
PY
