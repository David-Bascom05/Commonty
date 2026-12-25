# A box whose members' computers hold all the room it offers and use all of
# it, while its storage serves four devices without a pause and rebuilds what
# a lost box held. Every operation of the devices ends within the time one
# request may take, every lost piece is back within a rebuild's lease, and
# nothing of storage is killed or restarted.
import json
import time
from typing import Any, cast

# core/storage/net/src/resource.rs, FRAME_TIME; core/storage/store/src/repair.rs, LEASE_FOR
REQUEST, REBUILD = 60, 600
DEVICES = 4
named = {"a1": a1, "a2": a2, "b1": b1, "b2": b2}
boxes = cast(dict[str, dict[str, Any]], nix["boxes"])
room = cast(dict[str, int], nix["room"])
relay, owner = str(nix["relay"]), str(nix["owner"])
units = ["commonty-storage", "commonty-retention", "commonty-retention-custodian"]
pinned = {1: "NA-US-northeast", 2: "EU-DE"}
tpm: dict[str, str] = {}


def spec(name):
    b = boxes[name]
    direct = f"direct=http://{b['ip']}:7480&" if b["home"] == 1 else ""
    vouch = tpm[name].replace("+", "-").replace("/", "_").rstrip("=")
    return f"'net:{b['key']}?{direct}relay={relay}&tpm={vouch}'"


def device(d):
    env = f"COMMONTY_STORAGE_DIR={d}"
    laptop.succeed(f"echo {nix['recovery']} | {env} commonty-storage init --recover -", f"{env} commonty-storage worker {nix['workerKey']}")
    for name, b in boxes.items():
        laptop.succeed(f"{env} commonty-storage boxes add {spec(name)} --region {b['region']} --home {b['homeName']} --name {name}")
    laptop.succeed(f"{env} commonty-storage sync")
    for name, b in boxes.items():
        laptop.succeed(f"{env} commonty-storage protect-home {name} {pinned[b['home']]} house{b['home']}")


def pieces(name):
    # none yet: no folder
    return set(named[name].succeed(f"cd /data/storage/o/{owner} 2>/dev/null && find pieces -type f 2>/dev/null || true").split())


def alive():
    return {u: a1.succeed(f"systemctl show -P MainPID -P NRestarts -P ActiveState {u}").split() for u in units}


def load(what, seconds, during=None):
    laptop.succeed("systemctl reset-failed 'load*' 2>/dev/null || true", f"mkdir -p /tmp/logs/{what}")
    for n in range(DEVICES):
        laptop.succeed(f"systemd-run --unit=load{n} --setenv=PATH=$PATH sh -c 'exec python3 /etc/load.py {n} > /tmp/logs/{what}/{n}'")
    at = time.time()
    if during:
        during()
    time.sleep(max(0, seconds - (time.time() - at)))
    laptop.succeed("touch /tmp/load-stop")
    for n in range(DEVICES):
        laptop.wait_until_fails(f"systemctl is-active --quiet load{n}", timeout=4 * REQUEST)
    laptop.succeed("rm /tmp/load-stop")
    lines = laptop.succeed(f"cat /tmp/logs/{what}/*").splitlines()
    took: dict[str, list[float]] = {}
    bad = [line for line in lines if line.startswith("#")]
    for line in lines:
        if not line.startswith("#"):
            op, seconds_, code = line.split()
            took.setdefault(op, []).append(float(seconds_))
            if code != "0":
                bad.append(line)
    for op, t in took.items():
        t.sort()
        print(f"{what}: {op} {len(t)} times, middle {t[len(t) // 2]:.2f} s, longest {t[-1]:.2f} s")
    return took, bad


start_all()
for name, m in named.items():
    m.wait_for_unit("test-tpm-key.service")
    m.wait_for_unit("test-pool.service")
    tpm[name] = m.succeed("cat /var/lib/commonty/box-key.spki").strip()
told = json.dumps({n: {"tpm": t} for n, t in tpm.items()})
cloud.succeed(f"echo BOXES='{told}' > /run/storage-worker.env", "systemctl start storage-worker")
cloud.wait_for_open_port(8787)
for m in named.values():
    m.succeed("systemctl start commonty-storage")
    m.wait_for_open_port(7480)
cloud.wait_until_succeeds("test $(journalctl -u storage-worker | grep -c 'connected ') -ge 4", timeout=120)
device("/root/.local/share/commonty-storage")
for n in range(DEVICES):
    device(f"/tmp/writer{n}")
    device(f"/tmp/reader{n}")

rebuilt: dict[str, float] = {}


def grants():
    leases = json.loads(laptop.succeed(f"commonty-storage fleet status --worker {relay}"))["leases"]
    return [g["box"] for lease in leases.values() for g in lease["grants"]]


def lose(name):
    others = [n for n in named if n != name]

    def elsewhere():
        return set().union(*(pieces(n) for n in others))

    def lost_it():
        # pieces of files whose upload has ended by the time the box goes
        until = time.time() + 120
        while len(held := pieces(name)) < 8:
            assert time.time() < until, f"{name} was sent {len(held)} pieces in two minutes"
            time.sleep(2)
        time.sleep(20)
        lost = (held & pieces(name)) - elsewhere()
        assert lost
        named[name].succeed("systemctl stop commonty-storage")
        at = time.time()
        while not lost <= elsewhere():
            assert time.time() - at < REBUILD, "the lost box's pieces were not rebuilt within a rebuild's lease"
            time.sleep(1)
        rebuilt[name] = time.time() - at
        print(f"{name} lost: {len(lost)} pieces rebuilt in {rebuilt[name]:.0f} s")

    return lost_it


with subtest("the same load and the same loss with no computers, for comparison"):
    before, bad = load("alone", 120, lose("b1"))
    assert not bad, bad
    b1.succeed("systemctl reset-failed commonty-storage 2>/dev/null || true", "systemctl start commonty-storage")
    b1.wait_for_open_port(7480)
    cloud.wait_until_succeeds("test $(journalctl -u storage-worker | grep -c 'connected ') -ge 5", timeout=120)
    laptop.succeed("commonty-storage sync")

with subtest("computers hold all the room it offers"):
    print(a1.succeed("free -m; systemctl show commonty.slice commonty-storage.slice commonty-computers.slice -p Id -p MemoryMin -p MemoryMax -p CPUWeight"))
    # two of them, each with QEMU's own 256 MiB on top (core/compute/box, qemu.rs)
    mib, cores = room["memoryMiB"] // 2 - 256, room["cpuMillis"] // 2000
    a1.succeed("mkdir -p /data/computers")
    for i in range(2):
        a1.succeed(
            f"systemd-run --unit=commonty-computer-{i} --slice=commonty-computers.slice --property=OOMScoreAdjust=600 "
            f"--property=MemoryMax={(mib + 256) << 20} --property=CPUQuota={cores * 100}% "
            f"/run/current-system/sw/bin/python3 /etc/computer.py {mib} {cores} /data/computers/{i}"
        )
    for i in range(2):
        a1.wait_until_succeeds(f"journalctl -u commonty-computer-{i} -o cat | grep -q 'holds all of it'", timeout=120)
    was = alive()

with subtest("storage under full load and a repair beside them: in time, and nothing of it killed"):
    earlier = grants()
    after, bad = load("beside-computers", 120, lose("b2"))
    print(a1.succeed("free -m; cat /proc/pressure/memory /proc/pressure/io; systemctl status 'commonty-computer-*' --no-pager -n 3 || true"))
    events = a1.succeed("cat /sys/fs/cgroup/commonty.slice/commonty-storage.slice/memory.events")
    print(events, a1.succeed("systemctl show commonty-storage.slice -p MemoryPeak -p MemoryMax"))
    print(a1.execute("journalctl -k -u systemd-oomd -o cat --no-pager | grep -iE 'killed|out of memory'")[1])
    print(a1.execute("journalctl -u commonty-storage -o cat --no-pager | grep -iE 'busy|unavailable|timed out' | sort | uniq -c | sort -rn | head")[1])
    by = grants()
    for g in earlier:
        by.remove(g)
    print("rebuilds by box:", {n: by.count(b["key"]) for n, b in boxes.items()})
    longest, alone = (max(t for op in took.values() for t in op) for took in (after, before))
    for what, there, here in [("slowest operation", longest, alone), ("rebuild of a lost box", rebuilt["b2"], rebuilt["b1"])]:
        print(f"{what}: {there:.1f} s beside computers, {here:.1f} s without{': MORE THAN TWICE AS SLOW' if there > 2 * here else ''}")
    assert alive() == was, (was, alive())
    assert "oom_kill 0" in events.splitlines(), events
    assert boxes["a1"]["key"] in by, "the full box rebuilt nothing: this proves nothing of it"
    assert not bad, bad
    assert longest <= REQUEST, f"{longest} s"
