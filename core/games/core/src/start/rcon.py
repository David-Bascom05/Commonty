import base64, json, os, socket, struct, sys, threading, time
# its own name, so that a stop does not take it for the game
try: open("/proc/self/comm", "w").write("rcon")
except OSError: pass
kind, at, password, said = "rcon", "", "", []
args = iter(sys.argv[1:])
for a in args:
    if a == "-t": kind = next(args)
    elif a == "-a": at = next(args)
    elif a == "-p": password = next(args)
    elif a != "-s": said.append(a)
host, port = at.rsplit(":", 1)
def out(text):
    sys.stdout.write(text if text.endswith("\n") else text + "\n")
    sys.stdout.flush()
def exactly(s, n):
    b = b""
    while len(b) < n:
        more = s.recv(n - len(b))
        if not more: raise EOFError
        b += more
    return b
class Rcon:
    def __init__(self):
        self.s = socket.create_connection((host, int(port)), 5)
        self.put(1, 3, password)
        while True:
            who, what, _ = self.get()
            if what == 2: break
        if who == -1: sys.exit("rcon: the game refused the password")
    def put(self, who, what, body):
        b = struct.pack("<ii", who, what) + body.encode() + b"\0\0"
        self.s.sendall(struct.pack("<i", len(b)) + b)
    def get(self):
        b = exactly(self.s, struct.unpack("<i", exactly(self.s, 4))[0])
        return (*struct.unpack("<ii", b[:8]), b[8:-2].decode("utf-8", "replace"))
    def say(self, line):
        self.put(2, 2, line)
        answer = ""
        try:
            self.s.settimeout(5)
            while True:
                answer += self.get()[2]
                self.s.settimeout(0.3)
        except socket.timeout: pass
        # one that ends at the command answers nothing
        except (EOFError, OSError): self.over = True
        if answer: out(answer)
    over = False
class Web:
    over = False
    def say(self, line):
        s = socket.create_connection((host, int(port)), 5)
        key = base64.b64encode(os.urandom(16)).decode()
        s.sendall(("GET /%s HTTP/1.1\r\nHost: %s\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: %s\r\nSec-WebSocket-Version: 13\r\n\r\n" % (password, at, key)).encode())
        head = b""
        while b"\r\n\r\n" not in head: head += exactly(s, 1)
        if b" 101 " not in head.split(b"\r\n")[0]: sys.exit("rcon: the game refused")
        body = json.dumps(dict(Identifier=1, Message=line, Name="Commonty")).encode()
        mask, n = os.urandom(4), len(body)
        size = bytes([128 | n]) if n < 126 else b"\xfe" + struct.pack(">H", n)
        s.sendall(b"\x81" + size + mask + bytes(c ^ mask[i % 4] for i, c in enumerate(body)))
        # read before it is closed, or the command may be lost with it
        try: s.recv(1)
        except OSError: pass
def telnet():
    s = socket.create_connection((host, int(port)), 5)
    s.settimeout(None)
    if password: s.sendall(password.encode() + b"\n")
    def up():
        for line in sys.stdin: s.sendall(line.rstrip("\n").encode() + b"\n")
    threading.Thread(target=up, daemon=True).start()
    for line in s.makefile("r", errors="replace"): out(line)
try:
    if kind == "telnet": telnet()
    else:
        c = Web() if kind == "web" else Rcon()
        if said: c.say(" ".join(said))
        else:
            out("Waiting commands for %s (or type :q to exit)" % at)
            for line in sys.stdin:
                if line.strip(): c.say(line.rstrip("\n"))
                if c.over: sys.exit(1)
except (OSError, EOFError) as e: sys.exit("rcon: %s" % (e or "the game hung up"))
sys.stdout.flush()
os._exit(0)
