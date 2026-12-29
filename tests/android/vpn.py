# The world of vpn.sh, on the machine the emulator runs on: a name server, a
# site, a relay and a made-up box at a home. Each writes down who asked it for
# what. While <folder>/off is there the box says nothing, and while
# <folder>/portal is there the Wi-Fi wants to be signed in to.
# A name asked at the Wi-Fi's own server is `direct`, at any other `strange`, by
# another way than the Wi-Fi `carrier`, and encrypted at the Wi-Fi's own `sealed`.
#   vpn.py <folder>   (which has key.pem, for the encrypted ones)
import os, socket, ssl, struct, sys, threading

AT = sys.argv[1]
SITE, RELAY = "93.184.215.14", "81.2.69.143"
lock = threading.Lock()


def heard(who, what):
    with lock, open(f"{AT}/heard", "a") as f:
        f.write(f"{who} {what}\n")


def there(name):
    return os.path.exists(f"{AT}/{name}")


def named(q, who):
    i, name = 12, []
    while q[i]:
        name.append(q[i + 1:i + 1 + q[i]].decode())
        i += 1 + q[i]
    name, kind = ".".join(name).lower(), struct.unpack("!H", q[i + 1:i + 3])[0]
    heard(who, f"name {name}")
    if name.endswith(".metric.gstatic.com") and kind == 28:
        # what Android asks to see whether a server can do it encrypted
        return q[:2] + b"\x81\x80\0\1\0\1\0\0\0\0" + q[12:i + 5] + b"\xc0\x0c\0\x1c\0\1\0\0\0\1\0\x10" + socket.inet_pton(socket.AF_INET6, "2606:2800::14")
    known = name.endswith(".site.test")
    a = q[:2] + b"\x81" + (b"\x80" if known else b"\x83") + b"\0\1" + (b"\0\1" if known and kind == 1 else b"\0\0") + b"\0\0\0\0" + q[12:i + 5]
    if known and kind == 1:
        one = b"\xc0\x0c\0\1\0\1\0\0\0\1\0\4" + socket.inet_aton(RELAY if name.startswith("relay") else SITE)
        n = 100 if name.startswith("long") else 1
        a = a[:6] + struct.pack("!H", n) + a[8:] + one * n
    return a


def summed(b):
    s = sum(struct.unpack(f"!{(len(b) + 1) // 2}H", b + b"\0" * (len(b) % 2)))
    while s >> 16:
        s = (s & 0xFFFF) + (s >> 16)
    return ~s & 0xFFFF


def at_home(p):
    """What a site answers to a packet that went out at the home: a ping's echo, and to UDP `home`"""
    six = p[0] >> 4 == 6
    kind, src, dst, d = (p[6], p[8:24], p[24:40], p[40:]) if six else (p[9], p[12:16], p[16:20], p[(p[0] & 15) * 4:])
    to = socket.inet_ntop(socket.AF_INET6 if six else socket.AF_INET, dst)
    if kind == (58 if six else 1) and d[0] == (128 if six else 8):
        heard("home", f"ping {to}")
        d = bytes([129 if six else 0, 0, 0, 0]) + d[4:]
        spot = 2
    elif kind == 17:
        a, b = struct.unpack("!HH", d[:4])
        heard("home", f"udp {to} {b} {d[8:].decode(errors='replace').strip()[:60]}")
        d = struct.pack("!HHHH", b, a, 12, 0) + b"home"
        spot = 6
    else:
        heard("home", f"other {to} {kind}")
        return None
    sudo = dst + src + struct.pack("!IHBB", len(d), 0, 0, kind) if six else dst + src + struct.pack("!BBH", 0, kind, len(d)) if kind == 17 else b""
    d = d[:spot] + struct.pack("!H", summed(sudo + d) or 0xFFFF) + d[spot + 2:]
    if six:
        return struct.pack("!IHBB", 6 << 28, len(d), kind, 64) + dst + src + d
    h = struct.pack("!BBHHHBBH", 0x45, 0, 20 + len(d), 0, 0, 64, kind, 0) + dst + src
    return h[:10] + struct.pack("!H", summed(h)) + h[12:] + d


def box(b):
    if there("off"):
        return None
    if b[:1] == b"D":
        return b"D" + named(b[1:], "home")
    if b[0] >> 4 in (4, 6):
        return at_home(b)
    heard("box", b.decode(errors="replace")[:60])
    return b"the box"


def site(b):
    heard("direct", f"udp {b.decode(errors='replace').strip()[:60]}")
    return b"direct"


def udp(port, does):
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 1 << 21)
    s.bind(("127.0.0.1", port))
    while True:
        b, a = s.recvfrom(4000)
        try:
            r = does(b)
            if r:
                s.sendto(r, a)
        except (IndexError, ValueError, struct.error, OSError) as e:
            heard("wrong", f"{port} {e!r}")


def tcp(port, does):
    s = socket.create_server(("127.0.0.1", port))
    while True:
        c, _ = s.accept()
        threading.Thread(target=one, args=(c, does), daemon=True).start()


def one(c, does):
    try:
        with c:
            c.settimeout(10)
            c.sendall(does(c.recv(4000)))
    except OSError:
        pass


def sealed(port):
    how = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    how.load_cert_chain(f"{AT}/key.pem")
    s = socket.create_server(("127.0.0.1", port))
    while True:
        c, _ = s.accept()
        threading.Thread(target=asked, args=(how, c), daemon=True).start()


def asked(how, c):
    try:
        with c:
            c.settimeout(30)
            with how.wrap_socket(c, server_side=True) as c, c.makefile("rb") as f:
                while n := f.read(2):
                    a = named(f.read(int.from_bytes(n, "big")), "sealed")
                    c.sendall(len(a).to_bytes(2, "big") + a)
    except (OSError, IndexError, struct.error) as e:
        heard("wrong", f"sealed {e!r}")


def page(b):
    path, *_ = (b.decode(errors="replace").split() + ["", ""])[1:]
    host = next((line[5:].strip() for line in b.decode(errors="replace").splitlines() if line.lower().startswith("host:")), "")
    heard("direct", f"http {host}{path}")
    more = "Connection: close\r\n\r\n"
    if there("portal") and not host.startswith("hotel."):
        return f"HTTP/1.1 302 Found\r\nLocation: http://hotel.site.test/\r\nContent-Length: 0\r\n{more}".encode()
    if "generate_204" in path:
        return f"HTTP/1.1 204 No Content\r\n{more}".encode()
    return f"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 16\r\n{more}the hotel's page".encode()


def relay(_):
    heard("relay", "asked")
    return b"the relay"


for f, a in ((udp, (5353, lambda q: named(q, "direct"))), (udp, (5354, lambda q: named(q, "strange"))), (udp, (5355, lambda q: named(q, "carrier"))), (sealed, (8853,)), (udp, (7482, box)), (udp, (9009, site)), (tcp, (8081, page)), (tcp, (8443, relay))):
    threading.Thread(target=f, args=a).start()
print("there", flush=True)
