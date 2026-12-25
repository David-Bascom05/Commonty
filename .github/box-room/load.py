# One device's work until /tmp/load-stop is there: a new file saved and sent,
# then read on a device that has nothing of it. load.py <n> <files>
# (0: no end of its own); a line an operation: what, seconds, exit code
import os
import subprocess
import sys
import time

n, files = sys.argv[1], int(sys.argv[2])
writer, reader = f"/tmp/writer{n}", f"/tmp/reader{n}"


def run(what, device, *args):
    at = time.monotonic()
    done = subprocess.run(["commonty-storage", *args], env={**os.environ, "COMMONTY_STORAGE_DIR": device}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    print(what, f"{time.monotonic() - at:.2f}", done.returncode, flush=True)
    if done.returncode:
        print("#", done.stdout.strip()[-600:].replace("\n", " | "), flush=True)
    return done.returncode == 0


i = 0
while not os.path.exists("/tmp/load-stop") and (not files or i < files):
    i += 1
    name, src, out = f"load{n}-{i}", f"/tmp/src{n}", f"/tmp/out{n}"
    data = os.urandom(4 << 20)
    with open(src, "wb") as f:
        f.write(data)
    if run("put", writer, "put", src, name) and run("send", writer, "sync") and run("list", reader, "sync") and run("get", reader, "get", name, out):
        with open(out, "rb") as f:
            print("same 0 0" if f.read() == data else "same 0 1", flush=True)
