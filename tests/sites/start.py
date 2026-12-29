"""How soon a site's server answers after its VM is asked for, by the way it is started."""

import io, json, os, re, socket, statistics, subprocess, sys, tarfile, tempfile, time, http.client

E = os.environ
SERVER = "require('http').createServer((q,r)=>r.end('hello')).listen(3000,'127.0.0.1')"
work = tempfile.mkdtemp()
disk = f"{work}/site.disk"
b = io.BytesIO()
with tarfile.open(fileobj=b, mode="w:gz") as t:
    i = tarfile.TarInfo("server.js"); i.size = len(SERVER); i.mode = 0o755
    t.addfile(i, io.BytesIO(SERVER.encode()))
head = json.dumps({"deployment": "ab" * 32, "start": {"folder": "", "command": "node server.js"}, "size": len(b.getvalue())}).encode()
whole = head.ljust(8192, b"\0") + b.getvalue()
open(disk, "wb").write(whole + bytes(-len(whole) % 4096))
n = 0


def answered(sock):
    s = socket.socket(socket.AF_UNIX); s.settimeout(3)
    try:
        s.connect(sock); s.sendall(b"CONNECT 8080\n")
        f = s.makefile("rb")
        if not f.readline().startswith(b"OK"): return False
        s.sendall(b"GET / HTTP/1.0\r\n\r\n")
        return b"hello" in f.read()
    except OSError:
        return False
    finally:
        s.close()


def args(way, sock, serial="null", mem="512M,shared=on", cpus=1, extra=()):
    a = ["cloud-hypervisor", "--seccomp", "true", "--console", "off", "--rng", "src=/dev/urandom", "--serial", serial, "--cpus", f"boot={cpus},nested=off",
         "--memory", f"size={mem}", "--disk", f"path={E['IMAGE']},image_type=raw,readonly=on,sparse=off", f"path={disk},image_type=raw,readonly=on,sparse=off,serial=commonty-site",
         "--vsock", f"cid=3,socket={sock}", "--balloon", "size=0,deflate_on_oom=on,free_page_reporting=on", *extra]
    log = "console=ttyS0 loglevel=7" if serial != "null" else "quiet loglevel=0"
    quick = "random.trust_cpu=on tsc=reliable no_timer_check"
    base = E["CMDLINE"]
    for w in ("loglevel=4", "loglevel=7"): base = base.replace(w, "")
    if way == "firmware": a += ["--firmware", E["FIRMWARE"]]
    if way == "kernel": a += ["--kernel", E["KERNEL"], "--initramfs", E["INITRD"], "--cmdline", f"{base} {log}"]
    if way == "vmlinux": a += ["--kernel", E["VMLINUX"], "--initramfs", E["INITRD"], "--cmdline", f"{base} {log} {quick}"]
    if way == "own": a += ["--kernel", E["VMLINUX"], "--initramfs", E["OWN"], "--cmdline", f"panic=-1 {log} {quick}"]
    if way == "own-bz": a += ["--kernel", E["KERNEL"], "--initramfs", E["OWN"], "--cmdline", f"panic=-1 {log} {quick}"]
    return a


def start(way, wait=60, **k):
    global n
    n += 1
    sock = f"{work}/v{n}.sock"
    begun = time.time()
    p = subprocess.Popen(args(way, sock, **k), stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    while not answered(sock):
        if p.poll() is not None or time.time() - begun > wait:
            p.kill(); print(way, "did not come:", p.stderr.read().decode()[-1500:]); return None, p, sock
        time.sleep(0.01)
    return time.time() - begun, p, sock


def rss(p):
    t = open(f"/proc/{p.pid}/smaps_rollup").read()
    return int(re.search(r"^Rss: +(\d+)", t, re.M)[1]) // 1024


print("host:", os.cpu_count(), "processors")
subprocess.run(["cat", E["IMAGE"], E["VMLINUX"], E["INITRD"], E["OWN"]], stdout=subprocess.DEVNULL)
for way in ("firmware", "kernel", "vmlinux", "own-bz", "own"):
    took = []
    for _ in range(4):
        t, p, _s = start(way)
        if t is None: break
        took.append(t); mem = rss(p); p.kill(); p.wait()
    if took: print(f"{way:9} {' '.join(f'{x:.2f}' for x in took)}  middle {statistics.median(took):.2f} s, {mem} MB", flush=True)
for way in ("kernel", "own"):
    t, p, _s = start(way, cpus=2)
    print(way, "with 2 processors", t); p.kill(); p.wait()

# where the time goes, by the guest's own clock and by ours
for way in ("firmware", "vmlinux", "own"):
    log = f"{work}/{way}.log"
    t, p, _s = start(way, serial=f"file={log}")
    p.kill(); p.wait()
    text = open(log, errors="replace").read()
    print(f"==== {way}, with its log: {t}")
    lines = [l for l in text.splitlines() if re.search(r"^\S*\[ *\d", l)]
    last = 0.0
    for l in lines:
        at = float(re.search(r"\[ *([\d.]+)", l)[1])
        if at - last > 0.03 or re.search(r"site:|Run /|systemd\[1\]: (Startup|Queued|Reached|Switching)|Site|site's", l): print(f"+{at - last:.2f} {l[:150]}")
        last = at


def api(sock, what, body=None):
    s = socket.socket(socket.AF_UNIX); s.connect(sock)
    c = http.client.HTTPConnection("localhost"); c.sock = s
    c.request("PUT", f"/api/v1/{what}", body and json.dumps(body), {"Content-Type": "application/json"} if body else {})
    r = c.getresponse(); t = r.read()
    if r.status >= 300: print(what, r.status, t[:500])


# a snapshot of the started VM
for mem in ("512M,shared=on", "512M,shared=off"):
    ctl = f"{work}/api{len(mem)}.sock"; snap = f"{work}/snap{len(mem)}"; os.mkdir(snap)
    t, p, sock = start("own", mem=mem, extra=["--api-socket", f"path={ctl}"])
    if t is None: continue
    begun = time.time(); api(ctl, "vm.pause"); api(ctl, "vm.snapshot", {"destination_url": f"file://{snap}"})
    print(f"snapshot, {mem}: taken in {time.time() - begun:.2f} s, {sum(os.stat(f'{snap}/{f}').st_blocks for f in os.listdir(snap)) // 2048} MB on the disk", flush=True)
    p.kill(); p.wait()
    for how in ("copy", "ondemand"):
        took = []
        for _ in range(4):
            if os.path.exists(sock): os.unlink(sock)
            begun = time.time()
            q = subprocess.Popen(["cloud-hypervisor", "--seccomp", "true", "--restore", f"source_url=file://{snap},memory_restore_mode={how},resume=true"], stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
            while not answered(sock) and q.poll() is None and time.time() - begun < 15: time.sleep(0.005)
            if q.poll() is not None or time.time() - begun >= 15: q.kill(); print(how, "did not come:", q.stderr.read().decode()[-800:]); break
            took.append(time.time() - begun); m = rss(q); q.kill(); q.wait()
        if took: print(f"restored, {how}: {' '.join(f'{x:.2f}' for x in took)} s, {m} MB", flush=True)

# one kept warm: what it costs while nobody asks
t, p, sock = start("own")
if t:
    cpu = lambda: sum(map(int, open(f"/proc/{p.pid}/stat").read().rsplit(")", 1)[1].split()[11:13])) / os.sysconf("SC_CLK_TCK")
    time.sleep(3); a = cpu(); time.sleep(20); b_ = cpu()
    begun = time.time(); ok = answered(sock)
    print(f"warm: {rss(p)} MB, {(b_ - a) / 20 * 100:.2f} % of a processor while idle, answers in {(time.time() - begun) * 1000:.1f} ms ({ok})")
    p.kill()
