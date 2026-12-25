# load.py's round with the seconds of processor each step took itself, and one
# way to end: after so many files (0: until /tmp/load-stop). sends-load.py
# <writer> <reader> <name> <files>
import os
import resource
import subprocess
import sys
import time

writer, reader, tag, files = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])


# what each stripe's keep record was last signed on, by name: record, when,
# places, those that answered, refusals, the account's head
def marks(device):
    try:
        return {w[0]: w[1:] for w in (x.split() for x in open(f"{device}/keeps-signed"))}
    except OSError:
        return {}


def run(what, device, *args):
    before = marks(device)
    had, at = resource.getrusage(resource.RUSAGE_CHILDREN), time.monotonic()
    done = subprocess.run(["commonty-storage", *args], env={**os.environ, "COMMONTY_STORAGE_DIR": device}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    now = resource.getrusage(resource.RUSAGE_CHILDREN)
    cpu = now.ru_utime + now.ru_stime - had.ru_utime - had.ru_stime
    print(f"{int(time.time())} {tag} {what} {time.monotonic() - at:.2f} {cpu:.2f} {done.returncode}", flush=True)
    if args[0] == "sync":
        after = marks(device)
        same = [n for n in after if n in before]
        why = " ".join(f"{k} {sum(before[n][i] != after[n][i] for n in same)}" for i, k in enumerate(["record", "again", "places", "answered", "refused", "head"]))
        kinds = sorted({(m[2], m[3], m[4]) for m in after.values()})
        print(f"{int(time.time())} {tag} {what}-marks before {len(before)} after {len(after)} gone {len(set(before) - set(after))}; changed: {why}; {kinds}", flush=True)
        for x in done.stdout.splitlines():
            if x.startswith("storage:"):
                print(f"{int(time.time())} {tag} {what}-says {x[:400]}", flush=True)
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
