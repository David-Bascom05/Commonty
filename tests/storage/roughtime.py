# A Roughtime (RFC 10049 v1) authority for VM tests: it answers each request
# alone (an empty Merkle path), signed by a test key, with the time of this
# machine moved on by the seconds in the offset file. Three of them, with
# their own keys, make the policy a box's retention takes its time from
# (core/storage/store/src/time_evidence.rs), so a test can move signed time
# by months without touching any clock.
#   roughtime.py <seed byte> <udp+tcp port> <offset file>
import hashlib
import socket
import socketserver
import struct
import sys
import threading
import time

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

MAGIC = b"ROUGHTIM"
seed, port, offset_file = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
root = Ed25519PrivateKey.from_private_bytes(bytes([seed]) * 32)
online = Ed25519PrivateKey.from_private_bytes(bytes([seed + 20]) * 32)
VERSION = struct.pack("<I", 1)


def h(b):
    return hashlib.sha512(b).digest()[:32]


def tag(name):
    return struct.unpack("<I", name)[0]


def encode(fields):
    items = sorted(fields.items(), key=lambda kv: tag(kv[0]))
    out = struct.pack("<I", len(items))
    at = 0
    for i, (_, v) in enumerate(items):
        if i:
            out += struct.pack("<I", at)
        at += len(v)
    out += b"".join(k for k, _ in items) + b"".join(v for _, v in items)
    return out


def decode(b):
    n = struct.unpack_from("<I", b)[0]
    data = b[n * 8:]
    ends = [struct.unpack_from("<I", b, 4 + 4 * i)[0] for i in range(n - 1)] + [len(data)]
    keys = [b[n * 4 + 4 * i:n * 4 + 4 * i + 4] for i in range(n)]
    out, start = {}, 0
    for k, end in zip(keys, ends):
        out[k] = data[start:end]
        start = end
    return out


def now():
    try:
        extra = int(open(offset_file).read().strip() or 0)
    except FileNotFoundError:
        extra = 0
    return int(time.time()) + extra


def answer(packet):
    if len(packet) < 12 or packet[:8] != MAGIC:
        return None
    nonce = decode(packet[12:])[b"NONC"]
    dele = encode({b"PUBK": online.public_key().public_bytes_raw(), b"MINT": struct.pack("<Q", 0),
                   b"MAXT": struct.pack("<Q", 2**64 - 1)})
    cert = encode({b"SIG\0": root.sign(b"Roughtime v1 delegation signature\0" + dele), b"DELE": dele})
    srep = encode({b"VER\0": VERSION, b"VERS": VERSION, b"MIDP": struct.pack("<Q", now()),
                   b"RADI": struct.pack("<I", 1), b"ROOT": h(b"\0" + packet)})
    body = encode({b"TYPE": struct.pack("<I", 1), b"NONC": nonce, b"CERT": cert,
                   b"SIG\0": online.sign(b"Roughtime v1 response signature\0" + srep), b"SREP": srep,
                   b"PATH": b"", b"INDX": struct.pack("<I", 0)})
    return MAGIC + struct.pack("<I", len(body)) + body


class Tcp(socketserver.StreamRequestHandler):
    def handle(self):
        head = self.rfile.read(12)
        packet = head + self.rfile.read(struct.unpack_from("<I", head, 8)[0])
        reply = answer(packet)
        if reply:
            self.wfile.write(reply)


socketserver.ThreadingTCPServer.allow_reuse_address = True
tcp = socketserver.ThreadingTCPServer(("127.0.0.1", port), Tcp)
threading.Thread(target=tcp.serve_forever, daemon=True).start()
udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
udp.bind(("127.0.0.1", port))
while True:
    packet, peer = udp.recvfrom(65536)
    reply = answer(packet)
    if reply:
        udp.sendto(reply, peer)
