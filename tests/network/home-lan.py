# The program that looks at a box's home, on a made-up home network in
# network namespaces: a box, its router, a printer and a NAS, each with its
# own hardware address. Needs no rights and touches no real network:
#   unshare -Urnm python3 tests/network/home-lan.py <commonty-storage-box>
import json, os, shutil, socket, subprocess, sys, tempfile, time

BOX = sys.argv[1]
# where it really is: NixOS finds programs through /run, which is covered next
IP = os.path.realpath(shutil.which("ip"))
run = lambda *a: subprocess.run(a, check=True, capture_output=True, text=True).stdout
subprocess.run(["mount", "-t", "tmpfs", "tmpfs", "/run"], check=True)
os.makedirs("/run/netns", exist_ok=True)
run(IP, "link", "add", "home", "type", "bridge")
run(IP, "link", "set", "home", "up")

MAC = {"box": "02:aa:00:00:00:02", "router": "02:aa:00:00:00:01", "printer": "3c:2a:f4:00:00:01", "nas": "00:11:32:00:00:09"}
def host(name, ip):
    run(IP, "netns", "add", name)
    run(IP, "link", "add", f"v-{name}", "type", "veth", "peer", "name", "eth0", "netns", name, "address", MAC[name])
    run(IP, "link", "set", f"v-{name}", "master", "home", "up")
    run(IP, "-n", name, "addr", "add", f"{ip}/24", "dev", "eth0")
    run(IP, "-n", name, "link", "set", "eth0", "up")
    run(IP, "-n", name, "link", "set", "lo", "up")
host("box", "192.168.7.2"); host("router", "192.168.7.1"); host("printer", "192.168.7.20"); host("nas", "192.168.7.30")
run(IP, "-n", "box", "route", "add", "default", "via", "192.168.7.1")

# each port answers with who it is
SAYS = """
import socket, sys, threading, time
def one(p):
    s = socket.create_server(("0.0.0.0", p), reuse_port=False)
    while True:
        c, _ = s.accept(); c.sendall(f"{sys.argv[1]} {p}".encode()); c.close()
for p in sys.argv[2:]: threading.Thread(target=one, args=(int(p),)).start()
"""
going = []
def says(name, *ports):
    p = subprocess.Popen([IP, "netns", "exec", name, sys.executable, "-c", SAYS, name, *map(str, ports)])
    going.append(p); return p
says("router", 80); says("printer", 631, 9100, 80); says("nas", 445, 5000)
d = tempfile.mkdtemp(); sock = f"{d}/sock"
going.append(subprocess.Popen([IP, "netns", "exec", "box", BOX, "--config", "/none", "home", sock], env={**os.environ, "STATE_DIRECTORY": d}))
for _ in range(100):
    if os.path.exists(sock): break
    time.sleep(0.1)

def ask(a, timeout=60):
    s = socket.socket(socket.AF_UNIX); s.settimeout(timeout); s.connect(sock)
    s.sendall((json.dumps(a) + "\n").encode())
    out = b""
    while b := s.recv(65536): out += b
    line, _, rest = out.partition(b"\n")
    return json.loads(line), rest.decode()
opened = lambda name, port: ask({"do": "open", "mac": MAC[name], "port": port})

def check(what, ok):
    print(("ok   " if ok else "FAIL ") + what); failed.append(what) if not ok else None
failed = []
try:
    time.sleep(0.5)
    v, _ = opened("printer", 631)
    check("nothing is opened before a scan found it", "error" in v)
    began = time.time(); found = {f["mac"]: f for f in ask({"do": "scan"})[0]["found"]}
    print(f"     a scan took {time.time() - began:.1f} s")
    check("the printer, the NAS and the router are found, the box is not", set(found) == {MAC["printer"], MAC["nas"], MAC["router"]})
    check("their kinds", [found[MAC[n]]["kind"] for n in ("printer", "nas", "router")] == ["printer", "nas", "router"])
    check("their open ports", found[MAC["printer"]]["ports"] == [80, 631, 9100] and found[MAC["nas"]]["ports"] == [445, 5000])
    check("the printer is opened", opened("printer", 631) == ({"ok": True}, "printer 631"))

    # the router lends the printer's address to the NAS, and the printer another
    run(IP, "-n", "printer", "addr", "flush", "dev", "eth0"); run(IP, "-n", "nas", "addr", "flush", "dev", "eth0")
    run(IP, "-n", "nas", "addr", "add", "192.168.7.20/24", "dev", "eth0"); run(IP, "-n", "printer", "addr", "add", "192.168.7.44/24", "dev", "eth0")
    says("nas", 631); time.sleep(0.5)
    run(IP, "-n", "box", "neigh", "flush", "dev", "eth0")
    v, rest = opened("printer", 631)
    check("another device at its old address is never opened for it", "error" in v and rest == "")
    # a neighbour table that still has the old device there
    run(IP, "-n", "box", "neigh", "replace", "192.168.7.20", "lladdr", MAC["printer"], "nud", "stale", "dev", "eth0")
    v, rest = opened("printer", 631)
    check("nor by what the box last heard of it", "error" in v and rest == "")
    ask({"do": "scan"})
    check("after a scan it is opened where it is now", opened("printer", 631) == ({"ok": True}, "printer 631"))
    check("and the NAS where it is", opened("nas", 631) == ({"ok": True}, "nas 631"))
finally:
    for p in going: p.kill()
sys.exit(1 if failed else 0)
