#!/usr/bin/env bash
# replay.py and lock.py together, offline: a local server stands in for the
# internet; what is recorded through replay.py is locked by lock.py, then
# answered again by replay.py from the lock alone, byte for byte, including
# a body streamed without a length to an HTTP/1.0 client, a 304, a HEAD,
# a POST told apart by its body, a query carrying the clock, and a request
# never recorded (a miss).
#   PYTHON REPLAY LOCK CURL
set -euo pipefail
w=$(mktemp -d)
mkdir -p "$w/site/a" "$w/rec/stage-1"
head -c 3000000 /dev/urandom > "$w/site/a/big.bin"
echo small > "$w/site/a/small.txt"
cat > "$w/upstream.py" <<'EOF'
import http.server, sys
class H(http.server.SimpleHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        self.send_response(200); self.end_headers()
        self.wfile.write(b"posted " + body)
    def do_GET(self):
        if self.path == "/stream":
            # no length: the body ends when the connection does
            self.send_response(200); self.send_header("Connection", "close"); self.end_headers()
            self.wfile.write(b"streamed " * 1000); self.close_connection = True; return
        if self.path == "/same":
            self.send_response(304); self.end_headers(); return
        super().do_GET()
http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), lambda *a: H(*a, directory=sys.argv[2])).serve_forever()
EOF
"$PYTHON" "$w/upstream.py" 18990 "$w/site" & up=$!
"$PYTHON" "$REPLAY" record "$w/rec/stage-1/record" --ca "$w/ca1" --ready "$w/ready1" --https 127.0.0.1:18991 --http 127.0.0.1:18992 & rec=$!
trap 'kill $up $rec ${rep:-} 2>/dev/null || true; rm -rf "$w"' EXIT
for _ in $(seq 100); do [ -e "$w/ready1" ] && break; sleep 0.1; done
date +%s > "$w/rec/stage-1/time"
get() { "$CURL" -sS -H "Host: 127.0.0.1:18990" "$@"; }
asked() {
  get "http://127.0.0.1:$1/a/big.bin" | sha256sum
  get "http://127.0.0.1:$1/a/small.txt"
  get -0 "http://127.0.0.1:$1/stream" | sha256sum
  get -o /dev/null -w '%{http_code}\n' "http://127.0.0.1:$1/same"
  get -I "http://127.0.0.1:$1/a/small.txt" | grep -i '^content-length'
  get -d one "http://127.0.0.1:$1/post"; echo
  get -d two "http://127.0.0.1:$1/post"; echo
  # the clock in a query: asked again later, still answered
  get "http://127.0.0.1:$1/a/small.txt?ts=$2"
}
asked 18992 1796750000 > "$w/recorded"
kill $rec; wait $rec 2>/dev/null || true
"$PYTHON" "$LOCK" "$w/rec" "$w/out" >/dev/null
"$PYTHON" "$REPLAY" replay "$w/out/bundle/index-1.json" --blobs "$w/out/bundle/blobs" --misses "$w/misses" \
  --ca "$w/ca2" --ready "$w/ready2" --https 127.0.0.1:18993 --http 127.0.0.1:18994 & rep=$!
for _ in $(seq 100); do [ -e "$w/ready2" ] && break; sleep 0.1; done
kill $up
asked 18994 1796759999 > "$w/replayed"
diff "$w/recorded" "$w/replayed"
test "$(get -o /dev/null -w '%{http_code}' http://127.0.0.1:18994/never)" = 404
grep -qx 'GET http://127.0.0.1:18990/never' "$w/misses"
echo "replay: recorded and replayed alike"
