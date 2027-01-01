# A box as its owner's devices' way to the internet (docs/design/
# network-way-out.md): the real program behind its real firewall, a home with
# a router, a printer and a second network on public addresses, and a site
# outside. Touches no real network. In a machine that runs the box's units
# (way-out.nix), or by itself in namespaces of its own:
#   unshare -nm python3 tests/network/way-out-box.py <commonty-storage-box>
import fcntl, os, shutil, socket, struct, subprocess, sys, tempfile, threading, time

BOX, UNITS = sys.argv[1], sys.argv[2:] == ["units"]
tool = lambda n: os.path.realpath(shutil.which(n))
IP, NFT = tool("ip"), tool("nft")
def run(*a, **k): return subprocess.run(a, check=True, capture_output=True, text=True, **k).stdout
SIX = os.path.exists("/proc/net/if_inet6")
SITE, SITE6, WAN, OFFICE = "93.184.215.14", "2606:2800::14", "81.2.69.142", "44.10.0.9"
HOME6 = "2a02:1234:5678:9a"

d = tempfile.mkdtemp(); os.chmod(d, 0o755)
if not UNITS:
    subprocess.run(["mount", "--make-rprivate", "/"], check=True)
    subprocess.run(["mount", "-t", "tmpfs", "tmpfs", "/run"], check=True)
    open(f"{d}/resolv", "w").write("nameserver 192.168.7.1\n")
    subprocess.run(["mount", "--bind", f"{d}/resolv", "/etc/resolv.conf"], check=True)
    run(IP, "link", "set", "lo", "up")
os.makedirs("/run/netns", exist_ok=True)

def ns(name):
    run(IP, "netns", "add", name); run(IP, "-n", name, "link", "set", "lo", "up")
def wire(a, an, b, bn):
    at = lambda n: ["netns", n] if n else []
    run(IP, "link", "add", an, *at(a), "type", "veth", "peer", "name", bn, *at(b))
def addr(n, dev, *addrs):
    on = [IP, "-n", n] if n else [IP]
    for a in addrs:
        if ":" not in a or SIX: run(*on, "addr", "add", a, "dev", dev, *(["nodad"] if ":" in a else []))
    run(*on, "link", "set", dev, "up")
def route(n, *r):
    if ":" in " ".join(r):
        if not SIX: return
        r = ("-6", *r)
    run(IP, *(["-n", n] if n else []), *(r[:1] if r[0] == "-6" else ()), "route", "replace", *(r[1:] if r[0] == "-6" else r))

for n in ("router", "site", "printer", "office", "device"): ns(n)
# the home: the box, its router and a printer on one bridge in the router
run(IP, "-n", "router", "link", "add", "lan", "type", "bridge")
wire("", "home0", "router", "p-box"); wire("printer", "eth0", "router", "p-pr"); wire("router", "wan", "site", "eth0"); wire("router", "p-of", "office", "eth0")
for p in ("p-box", "p-pr"): run(IP, "-n", "router", "link", "set", p, "master", "lan", "up")
addr("router", "lan", "192.168.7.1/24", f"{HOME6}00::1/64"); addr("router", "wan", f"{WAN}/24", "2a03::2/64")
# another network of the home behind the router, by IPv6 beside the box's own
addr("router", "p-of", f"{HOME6}bb::1/64")
addr("office", "eth0", f"{HOME6}bb::9/64"); route("office", "default", "via", f"{HOME6}bb::1")
addr("printer", "eth0", "192.168.7.20/24", f"{HOME6}00::20/64")
addr("site", "eth0", "81.2.69.1/24", "2a03::1/64"); addr("site", "lo", f"{SITE}/32", f"{SITE6}/128")
# it answers from the address it was asked at
route("site", "192.168.7.0/24", "via", WAN, "src", SITE); route("site", f"{HOME6}00::/56", "via", "2a03::2", "src", SITE6); route("site", "44.10.0.0/24", "via", WAN, "src", SITE)
addr("", "home0", "192.168.7.2/24", f"{HOME6}00::2/64")
route("router", "default", "via", "81.2.69.1"); route("router", "default", "via", "2a03::1")
run(IP, "netns", "exec", "router", sys.executable, "-c", "open('/proc/sys/net/ipv4/ip_forward','w').write('1')" + ("; open('/proc/sys/net/ipv6/conf/all/forwarding','w').write('1')" if SIX else ""))
route("", "default", "via", "192.168.7.1"); route("", "default", "via", f"{HOME6}00::1")

# each TCP port answers who it is, each UDP port says back what it heard and who it is
SAYS = """
import socket, sys, threading
six = sys.argv[1] == "1"
def tcp(p):
    s = socket.create_server(("::" if six else "0.0.0.0", p), family=socket.AF_INET6 if six else socket.AF_INET, dualstack_ipv6=six)
    while True:
        c, a = s.accept(); c.sendall(f"{sys.argv[2]} {p}".encode()); c.close()
def udp(p):
    s = socket.socket(socket.AF_INET6 if six else socket.AF_INET, socket.SOCK_DGRAM); s.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 0) if six else None
    s.bind(("::" if six else "0.0.0.0", p))
    while True:
        b, a = s.recvfrom(2000); s.sendto(b + f" {sys.argv[2]} {p}".encode(), a)
for p in sys.argv[3:]:
    for f in (tcp, udp): threading.Thread(target=f, args=(int(p),)).start()
"""
going = []
def says(name, *ports):
    at = [IP, "netns", "exec", name] if name else []
    going.append(subprocess.Popen([*at, sys.executable, "-c", SAYS, str(int(SIX)), name or "box", *map(str, ports)]))
says("router", 53, 80); says("site", 25, 53, 80, 443); says("printer", 80); says("office", 80); says("", 8080)

failed = []
def check(what, ok):
    print(("ok   " if ok else "FAIL ") + what, flush=True)
    if not ok: failed.append(what)
# what each target should answer, the wrong ones shown: asked again for a
# while, as a network just changed takes a moment on a slow machine
def same(what, to, ask, should):
    for _ in range(10):
        got = ask()
        if got == should: break
        time.sleep(1)
    wrong = [f"{a}: {g}, not {s}" for a, g, s in zip(to, got, should) if g != s]
    if wrong: print("     " + "; ".join(wrong))
    check(what, got == should)

# connects as somebody: what the firewall lets through, whatever the program thinks
TRY = """
import os, socket, sys
if sys.argv[1] != "0": os.setgroups([]); os.setgid(int(sys.argv[1])); os.setuid(int(sys.argv[1]))
for t in sys.argv[3:]:
    a, _, p = t.rpartition(":")
    f = socket.AF_INET6 if ":" in a else socket.AF_INET
    s = socket.socket(f, socket.SOCK_STREAM if sys.argv[2] == "tcp" else socket.SOCK_DGRAM); s.settimeout(3)
    try:
        s.connect((a, int(p)))
        if sys.argv[2] == "udp": s.send(b"x")
        print(s.recv(99).decode().split(" ")[-2 if sys.argv[2] == "udp" else 0])
    except Exception as e: print("no")
"""
def tries(uid, kind, *to, at=None):
    on = [IP, "netns", "exec", at] if at else []
    return run(*on, sys.executable, "-c", TRY, str(uid), kind, *to).split()

sock = "/run/commonty-way-out/sock"
try:
    if UNITS:
        for _ in range(200):
            if os.path.exists(sock): break
            time.sleep(0.1)
        uid = int(run("id", "-u", "commonty-way-out"))
        pid = run("systemctl", "show", "-p", "MainPID", "--value", "commonty-way-out").strip()
        check("the program runs as its own user", os.stat(f"/proc/{pid}").st_uid == uid)
    else:
        uid, sock = 990, f"{d}/s/sock"
        os.mkdir(f"{d}/s"); os.chown(f"{d}/s", uid, uid)
        way = lambda *a: run(BOX, "--config", "/none", *a)
        home = lambda: run(NFT, "-f", "-", input=way("way-out-home"))
        run(NFT, "-f", "-", input=way("way-out-firewall", str(uid)) + way("way-out-home"))
        shutil.copy(BOX, f"{d}/box")
        going.append(subprocess.Popen([f"{d}/box", "--config", "/none", "way-out", sock], user=uid, group=uid, extra_groups=[]))
        for _ in range(100):
            if os.path.exists(sock): break
            time.sleep(0.1)
    for _ in range(50):
        if tries(0, "tcp", f"{SITE}:80", "192.168.7.20:80", "127.0.0.1:8080") == ["site", "printer", "box"]: break
        time.sleep(0.2)

    # a network on public addresses comes to the home while it runs
    refused = [f"{SITE}:25", "192.168.7.1:80", "192.168.7.20:80", "127.0.0.1:8080", "192.168.7.2:8080", f"{OFFICE}:80"]
    if SIX: refused += [f"{SITE6}:25", f"{HOME6}00::20:80", f"{HOME6}bb::9:80", f"{HOME6}00::2:8080", "::1:8080"]
    addr("office", "eth0", f"{OFFICE}/24"); addr("router", "p-of", "44.10.0.1/24"); route("office", "default", "via", "44.10.0.1")
    check("before it is the box's, that network is the internet", tries(uid, "tcp", f"{OFFICE}:80") == ["office"])
    # the box gets an address on it too
    run(IP, "-n", "router", "link", "set", "p-of", "master", "lan"); run(IP, "-n", "router", "addr", "flush", "dev", "p-of")
    run(IP, "-n", "router", "addr", "add", "44.10.0.1/24", "dev", "lan")
    if SIX: run(IP, "-n", "router", "addr", "add", f"{HOME6}bb::1/64", "dev", "lan", "nodad")
    addr("", "home0", "44.10.0.2/24")
    if UNITS: time.sleep(3)
    else: home()

    who = ["site", "router", "printer", "box", "box", "office"] + ["site", "printer", "office", "box", "box"] * SIX
    same("everybody else on the box reaches all of it", refused, lambda: tries(0, "tcp", *refused), who)
    check("the firewall alone refuses the program the home, the box and port 25", tries(uid, "tcp", *refused) == ["no"] * len(refused))
    check("by UDP too", tries(uid, "udp", *refused) == ["no"] * len(refused))
    names = ["192.168.7.1:53", f"{SITE}:80", f"{SITE}:53"] + ([f"{SITE6}:80"] if SIX else [])
    same("and lets it reach the internet and the name server", names, lambda: tries(uid, "tcp", *names), ["router", "site", "site"] + ["site"] * SIX)
    check("by UDP too, for names", tries(uid, "udp", *names[:1]) == ["router"])
    if failed and SIX:
        for n in ("", "router", "site"): print(run(IP, *(["-n", n] if n else []), "-6", "addr"), run(IP, *(["-n", n] if n else []), "-6", "route"))

    # the device: all it sends goes to the box's program
    tun = os.open("/dev/net/tun", os.O_RDWR)
    fcntl.ioctl(tun, 0x400454CA, struct.pack("16sH22x", b"way0", 0x0001 | 0x1000))
    run(IP, "link", "set", "way0", "netns", "device", "mtu", "1280")
    addr("device", "way0", "198.18.0.2/32", "fd63:6f6d:6d6f:6e::2/128")
    route("device", "default", "dev", "way0"); route("device", "default", "dev", "way0", "src", "fd63:6f6d:6d6f:6e::2")
    c = socket.socket(socket.AF_UNIX); c.connect(sock)
    frame = lambda kind, b: c.sendall(bytes([kind]) + struct.pack("!H", len(b)) + b)
    frame(2, socket.inet_pton(socket.AF_INET6, f"::ffff:{WAN}"))
    def up():
        while True: frame(0, os.read(tun, 2000))
    def down():
        f = c.makefile("rb")
        while h := f.read(3): os.write(tun, f.read(struct.unpack("!H", h[1:])[0]))
    for f in (up, down): threading.Thread(target=f, daemon=True).start()

    fast = time.time()
    dev = lambda kind, *to: tries(0, kind, *to, at="device")
    check("the device reaches a site", dev("tcp", f"{SITE}:80", f"{SITE}:443") == ["site"] * 2 and dev("udp", f"{SITE}:443") == ["site"])
    if SIX: check("by IPv6 too", dev("tcp", f"{SITE6}:80") == ["site"] and dev("udp", f"{SITE6}:443") == ["site"])
    check("names are asked of the box's name server", dev("udp", "198.18.0.1:53") == ["router"] and dev("tcp", "198.18.0.1:53") == ["router"])
    more = refused + ["192.168.7.1:53", "198.18.0.1:80", f"{WAN}:80"]
    check("not the home, the box, its router from outside, or port 25", dev("tcp", *more) == ["no"] * len(more) and time.time() - fast < 60)
    check("the router from outside would answer the box", tries(0, "tcp", f"{WAN}:80") == ["router"])
    check("by UDP neither", dev("udp", *more) == ["no"] * len(more))
    if UNITS:
        # the firewall gone, the program is gone with it, and both come back
        old = run("systemctl", "show", "-p", "MainPID", "commonty-way-out")
        subprocess.run(["systemctl", "kill", "-s", "KILL", "commonty-way-out-firewall"], check=True)
        for _ in range(300):
            now = run("systemctl", "show", "-p", "MainPID,ActiveState", "commonty-way-out")
            if old.strip() not in now and "ActiveState=active" in now: break
            time.sleep(0.1)
        else: check("after its firewall ended it runs again behind a new one", False)
        check("and is refused the same", tries(uid, "tcp", *refused) == ["no"] * len(refused))
finally:
    for p in going: p.kill()
sys.exit(1 if failed else 0)
