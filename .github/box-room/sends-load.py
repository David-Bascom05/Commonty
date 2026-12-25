# load.py's round with the seconds of processor each step took itself, and one
# way to end: after so many files (0: until /tmp/load-stop). sends-load.py
# <writer> <reader> <name> <files>
import os
import resource
import subprocess
import sys
import time

writer, reader, tag, files = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])


def run(what, device, *args):
    had, at = resource.getrusage(resource.RUSAGE_CHILDREN), time.monotonic()
    done = subprocess.run(["commonty-storage", *args], env={**os.environ, "COMMONTY_STORAGE_DIR": device}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    now = resource.getrusage(resource.RUSAGE_CHILDREN)
    cpu = now.ru_utime + now.ru_stime - had.ru_utime - had.ru_stime
    print(f"{int(time.time())} {tag} {what} {time.monotonic() - at:.2f} {cpu:.2f} {done.returncode}", flush=True)
    if done.returncode:
        print("#", done.stdout.strip()[-600:].replace("\n", " | "), flush=True)


i = 0
while not os.path.exists("/tmp/load-stop") and (not files or i < files):
    i += 1
    name, src = f"{tag}-{i}", f"/tmp/src-{tag}"
    with open(src, "wb") as f:
        f.write(os.urandom(4 << 20))
    run("put", writer, "put", src, name)
    run("send", writer, "sync")
    run("list", reader, "sync")
    run("get", reader, "get", name, f"/tmp/out-{tag}")
