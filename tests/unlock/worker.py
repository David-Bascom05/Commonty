# By hand: superseded by workers/unlock/worker.js
# What the unlock service does, for tests: it keeps each box's half, and gives
# it only to a request that box's TPM signed, from where it last was or where
# it was since approved, and never while marked stolen. /test/* stands in for
# the admin and the member.
import base64
import json
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.asymmetric.utils import encode_dss_signature

keys, shares, home, pending, approved, seen = {}, {}, {}, {}, {}, {}
stolen = set()
log = []
lock = threading.Lock()


def signed(box, message, signature):
    raw = base64.urlsafe_b64decode(signature + "=" * (-len(signature) % 4))
    if len(raw) == 64:
        raw = encode_dss_signature(
            int.from_bytes(raw[:32], "big"), int.from_bytes(raw[32:], "big")
        )
    try:
        key = serialization.load_der_public_key(base64.b64decode(keys[box]))
        key.verify(raw, message.encode(), ec.ECDSA(hashes.SHA256()))
        return True
    except Exception:
        return False


def box_request(path, body, ip):
    box, at = body["box"], int(body["at"])
    share, mac = body.get("share"), body.get("mac", "")
    words, last = {
        "/api/unlock": ("unlock", mac),
        "/api/unlock/checkin": ("unlock checkin", mac),
        "/api/unlock/share": ("unlock share", share),
    }[path]
    message = f"commonty {words} v1\0{box}\0{at}\0{last}"
    if box not in keys or not signed(box, message, body["sig"]):
        return 403, "not a box I know"
    if abs(time.time() - at) > 600 or at < seen.get(box, 0):
        return 403, "stale"
    seen[box] = at
    here = (ip, mac)
    if path == "/api/unlock/share":
        if box in shares:
            return 409, "already kept"
        shares[box] = share
        home[box] = here
        return 200, ""
    if box in stolen:
        return 403, "marked stolen"
    if path == "/api/unlock/checkin":
        home[box] = here
        return 200, ""
    if box not in shares:
        return 404, "nothing kept"
    kept = home.get(box, ("", ""))
    at_home = here[0] == kept[0] or (mac and mac == kept[1])
    if at_home or approved.pop(box, None) == here:
        home[box] = here
        pending.pop(box, None)
        return 200, shares[box]
    pending[box] = here
    return 202, "waiting for approval"


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def answer(self, status, text):
        data = text.encode()
        self.send_response(status)
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        with lock:
            state = {"log": log, "pending": list(pending), "kept": list(shares)}
            self.answer(200, json.dumps(state))

    def do_POST(self):
        length = int(self.headers.get("content-length") or 0)
        body = json.loads(self.rfile.read(length) or b"{}")
        with lock:
            box = body.get("box")
            if self.path == "/test/key":
                keys[box] = body["key"]
            elif self.path == "/test/stolen":
                (stolen.add if body["stolen"] else stolen.discard)(box)
            elif self.path == "/test/move":
                home[box] = ("203.0.113.9", "00:00:00:00:00:00")
            elif self.path == "/test/approve":
                approved[box] = pending[box]
            else:
                status, text = box_request(self.path, body, self.client_address[0])
                log.append([self.path, box, status])
                return self.answer(status, text)
            self.answer(200, "")


ThreadingHTTPServer(("0.0.0.0", 8000), Handler).serve_forever()
