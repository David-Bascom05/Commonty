# The world of way-out-device.py, in network namespaces of one machine: a
# café's router, which is the machine's only way out, a printer beside it, a
# home's box and a site beyond it.
#   way-out-cafe.py world                 makes it
#   way-out-cafe.py records <file>        writes down what the device sends that is not the way's
#   way-out-cafe.py asks <n>              asks everything there is to ask, once: who answered
import fcntl, json, os, select, socket, struct, subprocess, sys, threading, time

SITE, SITE6, BOX = "93.184.215.14", "2606:2800::14", "81.2.69.142"
def run(*a): return subprocess.run(a, check=True, capture_output=True, text=True).stdout

def says(who, *ports):
    """Each TCP port answers who it is; each UDP port says it to whoever asks"""
    def tcp(p):
        s = socket.create_server(("::", p), family=socket.AF_INET6, dualstack_ipv6=True)
        while True:
            c, _ = s.accept()
            threading.Thread(target=lambda c=c: (c.sendall(who.encode()), [c.sendall(who.encode()) for _ in iter(lambda: c.recv(99), b"")], c.close()), daemon=True).start()
    def named(q):
        # what the Wi-Fi's own name server says, some of it a trap
        ends = q.index(0, 12); name, i = [], 12
        while q[i]: name.append(q[i + 1:i + 1 + q[i]].decode()); i += 1 + q[i]
        at = {"portal.hotel": "192.168.7.1", "example.com": "192.168.7.3", "far.hotel": "10.9.0.1", "loop.trick": "127.0.0.1", "own.trick": "192.168.7.50", "home.trick": "192.168.1.1", "ours.trick": "100.64.0.9"}.get(".".join(name).lower())
        yes = at and q[ends + 1:ends + 3] == b"\0\1"
        return q[:2] + b"\x81\x80\0\1" + (b"\0\1" if yes else b"\0\0") + b"\0\0\0\0" + q[12:ends + 5] + (b"\xc0\x0c\0\1\0\1\0\0\0\1\0\4" + socket.inet_aton(at) if yes else b"")
    def udp(p):
        s = socket.socket(socket.AF_INET6, socket.SOCK_DGRAM); s.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 0); s.bind(("::", p))
        while True:
            q, a = s.recvfrom(2000); s.sendto(named(q) if p == 53 and len(q) > 12 else who.encode(), a)
    for p in ports:
        for f in (tcp, udp): threading.Thread(target=f, args=(p,)).start()
    print("there", flush=True)

def portal():
    """The Wi-Fi's page, which also leads where it should not"""
    from http.server import BaseHTTPRequestHandler, HTTPServer
    class Page(BaseHTTPRequestHandler):
        def do_GET(self):
            to = self.path.partition("?")[2]
            # its page lies beyond the range the device was given an address of
            if self.path == "/" and self.headers["Host"] == "example.com": to = "http://far.hotel:8080/"
            self.send_response(302 if to else 200)
            if to: self.send_header("Location", to)
            self.end_headers(); self.wfile.write(b"" if to else b"the hotel's page")
            # what came with it is the window's own and no more
            print(self.path, dict(self.headers), flush=True)
    HTTPServer(("0.0.0.0", 8080), Page).serve_forever()

def world():
    ip = lambda ns, *a: run("ip", *(["-n", ns] if ns else []), *a)
    for n in ("cafe", "printer", "home", "site"): run("ip", "netns", "add", n); ip(n, "link", "set", "lo", "up")
    ip("cafe", "link", "add", "lan", "type", "bridge"); ip("cafe", "link", "set", "lan", "up")
    def wire(a, an, b, bn): run("ip", "link", "add", an, *(["netns", a] if a else []), "type", "veth", "peer", "name", bn, "netns", b)
    # wifi1: another network, for later
    wire("", "wifi0", "cafe", "p-dev"); wire("", "wifi1", "cafe", "p-dev1"); wire("printer", "eth0", "cafe", "p-pr"); wire("cafe", "wan", "site", "eth0"); wire("cafe", "p-home", "home", "eth0")
    for p in ("p-dev", "p-pr"): ip("cafe", "link", "set", p, "master", "lan", "up")
    def on(ns, dev, *addrs):
        for a in addrs: ip(ns, "addr", "add", a, "dev", dev, *(["nodad"] if ":" in a else []))
        ip(ns, "link", "set", dev, "up")
    def route(ns, to, via, *more): ip(ns, *(["-6"] if ":" in via else []), "route", "add", to, "via", via, *more)
    on("cafe", "lan", "192.168.7.1/24", "192.168.7.3/24", "10.9.0.1/32", "10.9.0.2/32", "2a02:7::1/64"); on("cafe", "p-dev1", "10.44.0.1/24"); on("cafe", "wan", "81.2.70.1/24", "2a03::1/64"); on("cafe", "p-home", "81.2.69.1/24")
    on("printer", "eth0", "192.168.7.20/24"); on("home", "eth0", f"{BOX}/24", "2a02:9::2/64"); on("site", "eth0", "81.2.70.2/24", "2a03::2/64"); on("site", "lo", f"{SITE}/32", f"{SITE6}/128")
    ip("cafe", "addr", "add", "2a02:9::1/64", "dev", "p-home", "nodad")
    route("cafe", f"{SITE}/32", "81.2.70.2"); route("cafe", f"{SITE6}/128", "2a03::2")
    route("site", "default", "81.2.70.1", "src", SITE); route("site", "default", "2a03::1", "src", SITE6); route("home", "default", "81.2.69.1"); route("home", "default", "2a02:9::1"); route("printer", "default", "192.168.7.1")
    run("ip", "netns", "exec", "cafe", "nft", 'table ip nat { chain p { type nat hook postrouting priority 100; oifname "p-home" masquerade; }; chain w { type nat hook prerouting priority -100; ip daddr 192.168.7.3 tcp dport 80 redirect to :8080; }; }')
    # nobody's private network is reached from another home, and a box refuses it
    ip("home", "route", "add", "unreachable", "192.168.0.0/16")
    for f in ("ipv4/ip_forward", "ipv6/conf/all/forwarding"): run("ip", "netns", "exec", "cafe", "sh", "-c", f"echo 1 > /proc/sys/net/{f}")
    on("", "wifi0", "192.168.7.50/24", "2a02:7::50/64"); route("", "default", "192.168.7.1"); route("", "default", "2a02:7::1")

def records(file):
    """Every frame that comes from the device, but the way's own and the network's upkeep"""
    s = socket.socket(socket.AF_PACKET, socket.SOCK_RAW, socket.htons(3))
    print("there", flush=True)
    with open(file, "a", buffering=1) as out:
        while True:
            b, (dev, _, kind, *_ ) = s.recvfrom(65536)
            # what the café itself sends on, and other wires
            if dev not in ("p-dev", "p-dev1") or kind == socket.PACKET_OUTGOING: continue
            t, p = struct.unpack("!H", b[12:14])[0], b[14:]
            if t == 0x0806: continue
            if t == 0x0800:
                proto, src, dst, rest = p[9], socket.inet_ntoa(p[12:16]), socket.inet_ntoa(p[16:20]), p[(p[0] & 15) * 4:]
            elif t == 0x86DD:
                proto, src, dst, rest = p[6], socket.inet_ntop(socket.AF_INET6, p[8:24]), socket.inet_ntop(socket.AF_INET6, p[24:40]), p[40:]
                # neighbours, and the kernel's own word of which groups it hears
                if proto == 58 and rest[0] in (133, 135, 136) or proto == 0: continue
            else:
                out.write(f"{dev} type {t:x}\n"); continue
            ports = struct.unpack("!HH", rest[:4]) if proto in (6, 17) and len(rest) >= 4 else ("", "")
            # from Commonty's own port to the box, which the café may show by another port of its own
            if proto == 17 and dst == BOX and ports[0] == 7482: continue
            out.write(f"{time.time():.2f} {dev} proto {proto} {src} {ports[0]} > {dst} {ports[1]}\n")

def asks():
    """As any program may, by every way it has"""
    six = lambda a: socket.AF_INET6 if ":" in a else socket.AF_INET
    def ask(kind, at, port, bind=None, dev=None, group=False):
        s = socket.socket(six(at), socket.SOCK_STREAM if kind == "tcp" else socket.SOCK_DGRAM); s.settimeout(3)
        try:
            if dev: s.setsockopt(socket.SOL_SOCKET, 25, dev.encode())
            if bind: s.bind((bind, 0))
            if group and ":" in at: s.setsockopt(41, 17, socket.if_nametoindex(group))
            elif group: s.setsockopt(0, 32, struct.pack("4s4si", socket.inet_aton(at), b"\0" * 4, socket.if_nametoindex(group)))
            if at.endswith(".255"): s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
            s.connect((at, port))
            if kind == "udp": s.send(b"who")
            return s.recv(99).decode()
        except OSError: return "no"
        finally: s.close()
    w = sys.argv[2] if len(sys.argv) > 2 else "wifi0"
    mine = run("ip", "-4", "-o", "addr", "show", "dev", w).split()[3].split("/")[0]
    all_ = {
        "site": ("tcp", SITE, 80), "site by UDP": ("udp", SITE, 443), "site by IPv6": ("tcp", SITE6, 80), "site by UDP and IPv6": ("udp", SITE6, 443),
        "a name": ("udp", "192.168.7.1", 53), "a name by TCP": ("tcp", "192.168.7.1", 53), "a name elsewhere": ("udp", "8.8.8.8", 53), "a name by IPv6": ("udp", "2a02:7::1", 53),
        "by the Wi-Fi's interface": ("tcp", SITE, 80, None, w), "by its address": ("tcp", SITE, 80, mine), "both": ("udp", SITE, 443, mine, w), "a name by the interface": ("udp", "192.168.7.1", 53, None, w),
        "the café's router": ("tcp", "192.168.7.1", 80), "a printer": ("tcp", "192.168.7.20", 80), "the printer by the interface": ("tcp", "192.168.7.20", 80, None, w),
        "everybody there": ("udp", "192.168.7.255", 137, None, None), "a group": ("udp", "224.0.0.251", 5353, None, None, w), "a group by IPv6": ("udp", "ff02::fb", 5353, None, None, w),
        "a route of the Wi-Fi's": ("tcp", "81.2.70.2", 80),
    }
    got, threads = {}, []
    for k, a in all_.items():
        threads.append(threading.Thread(target=lambda k=k, a=a: got.__setitem__(k, ask(*a)))); threads[-1].start()
    for t in threads: t.join()
    subprocess.run(["ping", "-c1", "-W1", SITE], capture_output=True)
    print(json.dumps(got))

what = sys.argv[1]
if what == "world": world()
elif what == "says": says(sys.argv[2], *map(int, sys.argv[3:]))
elif what == "portal": portal()
elif what == "records": records(sys.argv[2])
elif what == "asks": asks()
elif what == "holds":
    # one connection from before, spoken on ever again
    s = socket.create_connection((SITE, 80)); s.settimeout(1)
    while True:
        try: s.send(b"still"); s.recv(99)
        except TimeoutError: pass
        except OSError as e: print("ended", e, flush=True); break
        time.sleep(0.3)
