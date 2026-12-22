# A fifth box joins a running four, and one of the five is removed. The boxes
# read the storage Worker's list hourly, as on a box: that they know of a
# change within a round or two (every five seconds here, every five minutes on
# a box) is the Worker's word in the answer to each round's report. No box is
# restarted at any point.
import json
import re
import time
from typing import Any, cast

four = {"a1": a1, "a2": a2, "b1": b1, "b2": b2}
named = {**four, "a3": a3}
boxes = cast(dict[str, dict[str, Any]], nix["boxes"])
relay = str(nix["relay"])
owner = str(nix["owner"])
tpm: dict[str, str] = {}
# a read is made again after 30 seconds at the least (listed.rs, EARLY), and a
# round and the reading loop are five seconds each
BOUND = 60


def until(what, check, timeout=300):
    start = time.time()
    while time.time() - start < timeout:
        if check():
            return time.time() - start
        time.sleep(1)
    for n, m in named.items():
        print(n, m.execute("journalctl -u commonty-storage --no-pager | tail -25")[1])
    print(cloud.execute("journalctl -u storage-worker --no-pager | tail -40")[1])
    raise Exception(f"timed out: {what}")


def listed(name):
    text = named[name].succeed("cat /var/lib/storage-key/boxes-list 2>/dev/null || true")
    return {n for n, b in boxes.items() if b["key"] in text}


def started(name):
    return named[name].succeed("systemctl show -p InvocationID --value commonty-storage").strip()


def worker(of):
    """The Worker deployed with these boxes, its rows kept"""
    listing = json.dumps({n: {"tpm": tpm[n]} for n in of})
    cloud.succeed(
        "systemctl stop storage-worker",
        f"echo {nix['workers']['new']} > /run/storage-worker.version",
        f"echo BOXES='{listing}' > /run/storage-worker.env",
        "systemctl start storage-worker",
    )
    cloud.wait_for_open_port(8787)


def pieces(name):
    out = named[name].succeed(f"cd /data/storage/o/{owner} 2>/dev/null && find pieces -type f || true")
    return set(out.split())


def lists_read():
    log = cloud.succeed("journalctl -u storage-worker --no-pager -o cat")
    return len(re.findall(r"POST /storage/boxes ", log))


def add(name):
    b = boxes[name]
    vouch = tpm[name].replace("+", "-").replace("/", "_").rstrip("=")
    spec = f"'net:{b['key']}?direct=http://{b['ip']}:7480&relay={relay}&tpm={vouch}'"
    laptop.succeed(f"commonty-storage boxes add {spec} --region {b['region']} --home {b['homeName']} --name {name}")


for m in [*named.values(), cloud, laptop]:
    m.start()
for name, m in named.items():
    m.wait_for_unit("test-tpm-key.service")
    m.wait_for_unit("test-pool.service")
    tpm[name] = m.succeed("cat /var/lib/commonty/box-key.spki").strip()
worker(named)

with subtest("four boxes that joined one after another know each other within the bound"):
    for m in four.values():
        m.succeed("systemctl start commonty-storage")
        m.wait_for_open_port(7480)
    took = until("four on every list", lambda: all(listed(n) == set(four) for n in four))
    print(f"four know each other after {took:.0f} s")
    assert took <= BOUND, took
runs = {n: started(n) for n in four}

files = [f"file{i}" for i in range(8)]
laptop.succeed(f"echo {nix['recovery']} | commonty-storage init --recover -", f"commonty-storage worker {nix['workerKey']}")
for name in four:
    add(name)
laptop.succeed("commonty-storage sync")
for f in files:
    laptop.succeed(f"head -c 400000 /dev/urandom > /tmp/{f}", f"commonty-storage put /tmp/{f} {f}")
laptop.succeed("commonty-storage sync")

with subtest("a fifth joins the running four"):
    a3.succeed("systemctl start commonty-storage")
    a3.wait_for_open_port(7480)
    took = until("the fifth on every list", lambda: all(listed(n) == set(named) for n in named))
    print(f"the fifth is known after {took:.0f} s")
    assert took <= BOUND, took
    assert {n: started(n) for n in four} == runs, "a box was restarted"
    add("a3")
    laptop.succeed("commonty-storage sync")

with subtest("a quiet fleet does not read the list"):
    before = lists_read()
    time.sleep(60)
    assert lists_read() == before, "the list was read with nothing changed"

with subtest("a removed box is cut off within the bound, and its pieces are rebuilt elsewhere"):
    gone = max(four, key=lambda n: len(pieces(n)))
    left = {n: m for n, m in named.items() if n != gone}
    lost = pieces(gone)
    assert lost, gone
    runs = {n: started(n) for n in named}
    worker(left)
    took = until(f"{gone} off every list", lambda: all(listed(n) == set(left) for n in left))
    print(f"{gone} is off every list after {took:.0f} s")
    assert took <= BOUND, took
    closed = 0
    for n, m in left.items():
        said = m.succeed("journalctl -u commonty-storage --no-pager -o cat | grep '1 box(es) no longer listed, cut off'")
        closed += sum(int(c) for c in re.findall(r"cut off \((\d+) open connections\)", said))
    # over the transport, those a sibling dialled (the feed's, repair's) as
    # well as those it took; and none left over the house network, by either side
    print(f"{closed} open connections with {gone} closed")
    assert closed > 0, "no sibling had a connection with it open"
    ip = boxes[gone]["ip"]
    until(
        f"no connection with {gone} left",
        lambda: all(m.succeed(f"ss -Htn state established '( dst {ip} )'").strip() == "" for m in left.values()),
        timeout=60,
    )
    # it still runs and still asks, and is told nothing: every sibling silent
    named[gone].wait_until_succeeds("journalctl -u commonty-storage --no-pager -o cat --since -8s | grep -E 'repair \\(disk 0\\).*waiting [1-9]'", timeout=60)
    until("its pieces on the others", lambda: lost <= set().union(*(pieces(n) for n in left)))
    assert {n: started(n) for n in named} == runs, "a box was restarted"
    # and it stays out: nothing with it since
    for m in left.values():
        assert m.succeed(f"ss -Htn state established '( dst {ip} )'").strip() == ""
    for f in files:
        laptop.succeed(f"commonty-storage get {f} /tmp/out", f"cmp /tmp/{f} /tmp/out")
