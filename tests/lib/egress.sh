#!/usr/bin/env bash
# A box's firewall rules for an account of its own, tried for real in network
# namespaces: a box, a home beside it and the internet. Needs root, nft, ip,
# python3 and setpriv, and no VM.
#   tests/lib/egress.sh <rules> <uid> sites    the sites program (os/services/sites)
#   tests/lib/egress.sh <rules> <uid> tunnel   the sites' tunnel (os/services/control)
#   tests/lib/egress.sh <rules> <uid> ci       a CI job's connections (os/services/ci)
# where <rules> is what the check sites-config (its files sites and tunnel), or
# ci-egress-rules, builds.
set -euo pipefail
rules=$(realpath "$1") uid=$2 whose=$3
here=$(mktemp -d)
box=box$$ out=out$$
trap 'kill $(jobs -p) 2>/dev/null || true; ip netns del $box 2>/dev/null || true; ip netns del $out 2>/dev/null || true; rm -r "$here"' EXIT
ip netns add $box; ip netns add $out
# the wire between them: two tap devices and a program that carries frames, for
# not every machine's kernel has veth
cat > "$here/wire.py" <<'P'
import fcntl, os, select, struct, sys
def tap(ns, name):
    with open(f"/run/netns/{ns}") as f: os.setns(f.fileno(), os.CLONE_NEWNET)
    fd = os.open("/dev/net/tun", os.O_RDWR)
    fcntl.ioctl(fd, 0x400454CA, struct.pack("16sH", name.encode(), 0x1002))  # TAP, no header
    return fd
a, b = tap(sys.argv[1], "wan"), tap(sys.argv[2], "far")
print("ready", flush=True)
while True:
    for fd in select.select([a, b], [], [])[0]:
        frame = os.read(fd, 65536)
        try: os.write(b if fd == a else a, frame)
        except OSError: pass  # the other end is not up yet
P
python3 "$here/wire.py" $box $out > "$here/w" &
for _ in $(seq 50); do grep -q ready "$here/w" && break; sleep 0.1; done
ip -n $box addr add 81.2.0.5/24 dev wan; ip -n $box addr add 192.168.1.5/24 dev wan
ip -n $out addr add 81.2.0.9/24 dev far; ip -n $out addr add 192.168.1.7/24 dev far
# the cloud's metadata address, the fleet's own network, another private one
for a in 169.254.169.254 100.64.0.7 10.10.0.7 1.1.1.1 198.41.192.7; do ip -n $out addr add $a/32 dev far; done
six=
if [ -e /proc/sys/net/ipv6 ]; then
  six=2a02:1234::7
  ip -n $box addr add 2a02:1234::5/64 dev wan nodad; ip -n $out addr add $six/64 dev far nodad
fi
for n in $box $out; do ip -n $n link set lo up; done
ip -n $box link set wan up; ip -n $box route add default via 81.2.0.9; ip -n $out link set far up
{ echo 'table inet tried {'; cat "$rules"; echo '}'; } > "$here/rules"
ip netns exec $box nft -f "$here/rules"

cat > "$here/listen.py" <<'P'
import socket, sys, threading
# answers "yes" on each address:port given, over TCP and UDP
def tcp(s):
    while True:
        c, _ = s.accept(); c.sendall(b"yes"); c.close()
def udp(s):
    while True:
        s.sendto(b"yes", s.recvfrom(9)[1])
for at in sys.argv[1:]:
    ip, port = at.rsplit(",", 1)
    family = socket.AF_INET6 if ":" in ip else socket.AF_INET
    s = socket.socket(family); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind((ip, int(port))); s.listen()
    u = socket.socket(family, socket.SOCK_DGRAM); u.bind((ip, int(port)))
    threading.Thread(target=tcp, args=(s,)).start(); threading.Thread(target=udp, args=(u,)).start()
print("ready", flush=True)
P
cat > "$here/ask.py" <<'P'
import socket, sys
kind, ip, port = sys.argv[1:]
s = socket.socket(socket.AF_INET6 if ":" in ip else socket.AF_INET, socket.SOCK_DGRAM if kind == "udp" else socket.SOCK_STREAM)
s.settimeout(2)
s.connect((ip, int(port)))
if kind == "udp": s.send(b"?")
sys.exit(s.recv(3) != b"yes")
P
chmod 755 "$here"; chmod 644 "$here"/*
ip netns exec $out python3 "$here/listen.py" 81.2.0.9,443 81.2.0.9,80 81.2.0.9,25 81.2.0.9,53 192.168.1.7,443 192.168.1.7,80 192.168.1.7,53 169.254.169.254,80 100.64.0.7,80 10.10.0.7,80 1.1.1.1,53 1.1.1.1,443 198.41.192.7,7844 198.41.192.7,443 81.2.0.9,7844 ${six:+$six,443} > "$here/a" &
ip netns exec $box python3 "$here/listen.py" 127.0.0.1,443 127.0.0.1,7495 127.0.0.1,7498 127.0.0.1,7844 127.0.0.1,53 81.2.0.5,443 > "$here/b" &
# the program itself, by its account
ip netns exec $box setpriv --reuid="$uid" --regid="$uid" --clear-groups python3 "$here/listen.py" 127.0.0.1,7497 > "$here/c" &
for f in a b c; do for _ in $(seq 50); do grep -q ready "$here/$f" && break; sleep 0.1; done; grep -q ready "$here/$f"; done

root() { ip netns exec $box python3 "$here/ask.py" "$@" 2>/dev/null; }
program() { ip netns exec $box setpriv --reuid="$uid" --regid="$uid" --clear-groups python3 "$here/ask.py" "$@" 2>/dev/null; }
bad=0
reaches() { if root "$@" && program "$@"; then echo "reached: $*"; else echo "NOT REACHED: $*"; bad=1; fi; }
# the box itself does reach each: only the program's account is held back
refused() { if ! root "$@"; then echo "NOT THERE AT ALL: $*"; bad=1; elif program "$@"; then echo "REACHED: $*"; bad=1; else echo "refused: $*"; fi; }

home() {
  refused tcp 192.168.1.7 443; refused tcp 192.168.1.7 80; refused udp 192.168.1.7 53
  refused tcp 169.254.169.254 80; refused tcp 100.64.0.7 80; refused tcp 10.10.0.7 80
  refused tcp 127.0.0.1 443; refused tcp 127.0.0.1 7495; refused udp 127.0.0.1 53; refused tcp 81.2.0.5 443
  if [ -n "$six" ]; then refused tcp $six 443; else echo "not tried: IPv6, which this kernel has not"; fi
}
[ $whose = tunnel ] || reaches tcp 81.2.0.9 443
home
case $whose in
  sites)
    # it answers the front door, and asks nothing but https
    if root tcp 127.0.0.1 7497; then echo "answers the front door"; else echo "DOES NOT ANSWER THE FRONT DOOR"; bad=1; fi
    refused tcp 127.0.0.1 7497
    refused tcp 81.2.0.9 80; refused tcp 81.2.0.9 25; refused udp 81.2.0.9 443; refused udp 81.2.0.9 53 ;;
  tunnel)
    # visitors go to the way in for sites; names and servers are Cloudflare's
    reaches tcp 127.0.0.1 7498; reaches udp 1.1.1.1 53; reaches tcp 1.1.1.1 53
    reaches tcp 198.41.192.7 7844; reaches udp 198.41.192.7 7844
    refused tcp 127.0.0.1 7844; refused tcp 127.0.0.1 7497
    refused tcp 81.2.0.9 443; refused tcp 81.2.0.9 80; refused tcp 81.2.0.9 25; refused udp 81.2.0.9 53
    refused tcp 81.2.0.9 7844; refused tcp 198.41.192.7 443; refused tcp 1.1.1.1 443 ;;
  ci) reaches tcp 81.2.0.9 80; reaches udp 81.2.0.9 53 ;;
  *) echo "whose: sites, tunnel or ci"; exit 2 ;;
esac
exit $bad
