# The most a box's way out may be made to hold: four devices, each with all
# the connections it may have, to a site that sends without end and never
# reads, while the devices do the same. After way-out-box.py in the same
# machine, whose home and site it uses:
#   way-out-full.py <connections of all devices together>
import fcntl, os, shutil, socket, struct, subprocess, sys, threading, time

MOST = int(sys.argv[1])
IP = os.path.realpath(shutil.which("ip"))
SITE, WAN = "93.184.215.14", "81.2.69.142"
def run(*a): return subprocess.run(a, check=True, capture_output=True, text=True).stdout
def unit(*what): return run("systemctl", "show", "commonty-way-out", *(x for w in what for x in ("-P", w))).split()

# what the system's own limit for all connections would hide on a larger box
open("/proc/sys/net/ipv4/tcp_mem", "w").write("1000000 1500000 2000000")

# both ends: all of them sent to until nothing more fits, and none read
ENDS = """
import resource, select, socket, sys, time
resource.setrlimit(resource.RLIMIT_NOFILE, (8192, 8192))
listens, at, port, n = sys.argv[1] == "site", sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
p, all_, block, up = select.epoll(), {}, bytes(65536), set()
def add(s): s.setblocking(False); all_[s.fileno()] = s; p.register(s, select.EPOLLOUT | select.EPOLLET)
def small(s):
    s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4096); s.setsockopt(socket.SOL_SOCKET, socket.SO_SNDBUF, 4096); return s
if listens:
    l = small(socket.socket()); l.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); l.bind((at, port)); l.listen(n); l.setblocking(False); p.register(l, select.EPOLLIN)
else:
    for _ in range(n):
        s = small(socket.socket()); s.setblocking(False); s.connect_ex((at, port)); add(s)
said = time.time()
while True:
    for f, e in p.poll(1):
        if listens and f == l.fileno():
            try: add(l.accept()[0])
            except BlockingIOError: pass
            continue
        s = all_.get(f)
        try:
            while s: s.send(block); up.add(f)
        except BlockingIOError: pass
        except OSError: up.discard(f); all_.pop(f).close()
    if time.time() - said > 2: said = time.time(); print(len(up), flush=True)
"""
def end(ns, *a):
    return subprocess.Popen([IP, "netns", "exec", ns, sys.executable, "-c", ENDS, *map(str, a)], stdout=subprocess.PIPE, text=True)

for ns in ("site",): subprocess.run([IP, "netns", "exec", ns, "sysctl", "-qw", "net.core.somaxconn=8192", "net.ipv4.tcp_max_syn_backlog=8192"], check=True)
going, up = [end("site", "site", SITE, 9000, 8192)], {}
def device(i):
    ns, dev = f"full{i}", f"full{i}"
    run(IP, "netns", "add", ns)
    tun = os.open("/dev/net/tun", os.O_RDWR)
    fcntl.ioctl(tun, 0x400454CA, struct.pack("16sH22x", dev.encode(), 0x0001 | 0x1000))
    run(IP, "link", "set", dev, "netns", ns, "mtu", "1280")
    run(IP, "-n", ns, "addr", "add", "198.18.0.2/32", "dev", dev); run(IP, "-n", ns, "link", "set", dev, "up"); run(IP, "-n", ns, "route", "add", "default", "dev", dev)
    c = socket.socket(socket.AF_UNIX); c.connect("/run/commonty-way-out/sock")
    frame = lambda kind, b: c.sendall(bytes([kind]) + struct.pack("!H", len(b)) + b)
    frame(2, socket.inet_pton(socket.AF_INET6, f"::ffff:{WAN}"))
    def there():
        while True: frame(0, os.read(tun, 2000))
    def back():
        f = c.makefile("rb")
        while h := f.read(3): os.write(tun, f.read(struct.unpack("!H", h[1:])[0]))
    p = end(ns, "device", SITE, 9000, 1024); going.append(p)
    def counts():
        for l in p.stdout: up[i] = int(l)
    for f in (there, back, counts): threading.Thread(target=f, daemon=True).start()

before, ok = unit("MainPID"), True
try:
    for i in range(4): device(i)
    most, still, began = 0, 0, time.time()
    while time.time() - began < 240 and still < 10:
        time.sleep(3)
        now, have = int(unit("MemoryCurrent")[0]) >> 20, sum(up.values())
        still = still + 1 if have >= MOST and now <= most else 0
        most = max(most, now)
        print(f"{time.time() - began:.0f} s: {have} connections, {now} MiB", flush=True)
        if unit("MainPID") != before: break
    peak, limit = (int(x) >> 20 for x in unit("MemoryPeak", "MemoryMax"))
    print(f"at most {peak} MiB of {limit}")
    for what, good in (("it is the same program still", unit("MainPID") == before), (f"{MOST} connections", have >= MOST), ("a fifth of its memory is left", peak < limit * 4 // 5)):
        print(("ok   " if good else "FAIL ") + what); ok &= good
finally:
    for p in going: p.kill()
sys.exit(0 if ok else 1)
