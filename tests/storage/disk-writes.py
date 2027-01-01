# One small piece after another through the box's storage service, onto one of
# its disks (core/storage/store/src/retention_rpc.rs): until that disk is gone
import json
import socket
import sys

disk = int(sys.argv[1])


def put(n):
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(60)
    s.connect("/run/commonty-retention/store.sock")
    for part in (json.dumps({"disk": disk, "op": "Put", "name": f"o/{'0' * 64}/pieces/{n:08}"}).encode(), b"x" * 5000):
        s.sendall(len(part).to_bytes(8, "little") + part)
    size = int.from_bytes(s.recv(8, socket.MSG_WAITALL), "little")
    return json.loads(s.recv(size, socket.MSG_WAITALL))["error"]


n = 0
while (error := put(n)) is None:
    n += 1
    if n % 20 == 0:
        print("written", n, flush=True)
print("ended", error, flush=True)
