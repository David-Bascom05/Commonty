import json
import re

start_all()
box.wait_for_open_port(8000)
box.wait_for_open_port(8001)
edge.wait_for_unit("nginx.service")
for port in (4430, 4431, 4432):
    edge.wait_for_open_port(port)
visitor.wait_for_unit("multi-user.target")

# the home line: 20 Mbit/s up, 100 down, 30 ms there and back to the edge; the
# visitor 20 ms from the edge at 100 Mbit/s. What is sent by each is shaped
UP = "delay 15ms rate 20mbit"
box.succeed(f"tc qdisc add dev eth1 root netem {UP} limit 1000")
edge.succeed(
    "tc qdisc add dev eth1 root handle 1: prio bands 3 priomap 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0",
    "tc qdisc add dev eth1 parent 1:2 netem delay 15ms rate 100mbit limit 1000",
    "tc qdisc add dev eth1 parent 1:3 netem delay 10ms rate 100mbit limit 1000",
    "tc filter add dev eth1 parent 1: protocol ip u32 match ip dst $(getent ahostsv4 box | awk '{print $1; exit}') flowid 1:2",
    "tc filter add dev eth1 parent 1: protocol ip u32 match ip dst $(getent ahostsv4 visitor | awk '{print $1; exit}') flowid 1:3",
)
visitor.succeed("tc qdisc add dev eth1 root netem delay 10ms rate 100mbit limit 1000")
print(visitor.succeed("ping -c 5 edge"), edge.succeed("ping -c 5 box"))

def seconds(t):
    for unit, k in (("us", 1e-6), ("ms", 1e-3), ("s", 1)):
        if t.endswith(unit):
            return float(t.strip("+").removesuffix(unit)) * k
    raise ValueError(t)


def first(port, more=""):
    """A new connection's first byte, and its TLS done, in seconds"""
    form = '{"connected": %{time_appconnect}, "first": %{time_starttransfer}, "code": %{response_code}}'
    return json.loads(visitor.succeed(f"curl -sk --http2 --compressed -o /dev/null -w '{form}' {more} https://edge:{port}/"))


def whole(port):
    """The page and everything it names, from the end of TLS to the last byte,
    with windows as large as a browser's"""
    out = visitor.succeed(f"nghttp -nas -w22 -W23 https://edge:{port}/ 2>&1")
    rows = re.findall(r"^\s*\d+\s+(\+\S+)\s+\S*\s*\+\S+\s+\S+\s+(\d+)\s+\S+\s+/", out, re.M)
    assert len(rows) == 9 and all(code == "200" for _, code in rows), out
    return max(seconds(t) for t, _ in rows)


def middle(values):
    return sorted(values)[len(values) // 2]


def measure(port):
    firsts = [first(port) for _ in range(7)]
    assert all(f["code"] == 200 for f in firsts), firsts
    connected = middle([f["connected"] for f in firsts])
    return {"first": middle([f["first"] for f in firsts]), "page": connected + middle([whole(port) for _ in range(5)])}


for port in (4430, 4431, 4432):
    whole(port)  # the edge's connections to the box open, and its cache filled
got = {"from the box": measure(4430), "not compressed ahead": measure(4431), "hashed files kept by the edge": measure(4432)}

# a visitor who has been here: the page is asked for again, and is unchanged
tag = visitor.succeed("curl -skI --compressed https://edge:4430/ | grep -i ^etag | cut -d' ' -f2 | tr -d '\\r'").strip()
again = [first(4430, f"-H 'if-none-match: {tag}'") for _ in range(7)]
assert all(f["code"] == 304 for f in again), again
got["a visitor who comes back"] = {"first": middle([f["first"] for f in again]), "page": middle([f["first"] for f in again])}

for what, t in got.items():
    print(f"SPEED {what}: first byte {t['first'] * 1000:.0f} ms, whole page {t['page'] * 1000:.0f} ms")

# what holds on any machine: which way is quicker, not how quick
assert got["from the box"]["page"] < got["not compressed ahead"]["page"], got
assert got["hashed files kept by the edge"]["page"] < got["from the box"]["page"], got
