#!/usr/bin/env python3
# In the provisioning VM only: every name resolves to the one address QEMU
# forwards to the build's replay server (replay.py); no IPv6 answers.
import socket
import struct
import sys

ADDRESS = socket.inet_aton(sys.argv[2] if len(sys.argv) > 2 else "10.0.2.100")
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.bind((sys.argv[1] if len(sys.argv) > 1 else "127.0.1.53", 53))
while True:
    q, peer = s.recvfrom(4096)
    if len(q) < 12:
        continue
    i, end = 12, 12
    while i < len(q) and q[i]:
        i += q[i] + 1
    end = i + 5
    if end > len(q):
        continue
    qtype = struct.unpack(">H", q[i + 1:i + 3])[0]
    question = q[12:end]
    answers = b""
    if qtype == 1:
        answers = b"\xc0\x0c" + struct.pack(">HHIH", 1, 1, 60, 4) + ADDRESS
    flags = 0x8180 | (q[2] & 0x01) << 8
    header = q[:2] + struct.pack(">HHHHH", flags, 1, 1 if answers else 0, 0, 0)
    s.sendto(header + question + answers, peer)
