# A box whose members' computers hold all the room it offers and use all of
# it, while its storage serves four devices without a pause and rebuilds what
# a lost box held. Beside computers the storage keeps at least
# half the speed it has without them, every lost piece is back within a
# rebuild's lease, and nothing of storage is killed or restarted.
import json
import os
import statistics
import time
from typing import Any, cast

print("measured:", nix["measured"])

# core/storage/net/src/resource.rs, FRAME_TIME; core/storage/store/src/repair.rs, LEASE_FOR
REQUEST, REBUILD = 60, 600
DEVICES = 2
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


# of each kind of load, the seconds storage waited for a processor, of how many
waited: dict[str, list[float]] = {}


# every device `files` files, or as many as it can in `seconds`
def load(what, seconds=0, during=None, files=0):
    laptop.succeed("systemctl reset-failed 'load*' 2>/dev/null || true", f"mkdir -p /tmp/logs/{what}")
    for n in range(DEVICES):
        laptop.succeed(f"systemd-run --unit=load{n} --setenv=PATH=$PATH sh -c 'exec python3 /etc/load.py {n} {files} > /tmp/logs/{what}/{n}'")
    at, had = time.time(), spent()
    if during:
        during()
    for n in range(DEVICES if files else 0):
        laptop.wait_until_fails(f"systemctl is-active --quiet load{n}", timeout=files * 4 * REQUEST)
    time.sleep(max(0, seconds - (time.time() - at)))
    now, for_ = spent(), time.time() - at
    total = waited.setdefault(what.split("-")[0], [0.0, 0.0])
    total[0] += now["storage cpu wait"] - had["storage cpu wait"]
    total[1] += for_
    print(f"{what}: {for_:.0f} s; " + "; ".join(f"{k} {(now[k] - had[k]):.1f}" for k in now))
    # the fault ends with the measured time: a file under way could not end under it
    if what == "fault":
        weights(50, 20)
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
    print(f"{what}: {cloud.succeed('cat /proc/sys/net/netfilter/nf_conntrack_count /proc/sys/net/netfilter/nf_conntrack_max').split()} connections at the relay")
    # a relay that drops packets makes every time here meaningless
    cloud.fail("journalctl -k | grep 'table full'")
    for op, t in took.items():
        t.sort()
        print(f"{what}: {op} {len(t)} times, middle {t[len(t) // 2]:.2f} s, longest {t[-1]:.2f} s")
    return took, bad



# a1 has two of the host's cores to itself, whatever runs on it, and every
# other machine the other two: what a1's computers take, they take from a1
def cores(which, *machines):
    os.sched_setaffinity(0, which)
    for m in machines:
        m.start()


assert (os.cpu_count() or 0) >= 4
cores({0, 1}, a1)
cores({2, 3}, a2, b1, b2, cloud, laptop)

SLICES = {"all": "", "system": "system.slice", "services": "commonty.slice", "storage": "commonty.slice/commonty-storage.slice", "computers": "commonty.slice/commonty-computers.slice"}


# seconds so far: CPU and waits of each slice on a1, both machines' disks, the host's cores
def spent():
    out: dict[str, float] = {}
    for name, path in SLICES.items():
        here = f"/sys/fs/cgroup/{path}"
        got = a1.execute(f"grep -h usage_usec {here}/cpu.stat; for r in cpu io memory; do cat {here}/$r.pressure 2>/dev/null || cat /proc/pressure/$r; done")[1]
        kinds = iter(["cpu wait", "io wait", "memory wait"])
        kind = ""
        for line in got.splitlines():
            if line.startswith("usage_usec"):
                out[f"{name} cpu"] = int(line.split()[1]) / 1e6
            elif line.startswith("some"):
                kind = next(kinds)
                out[f"{name} {kind}"] = int(line.split("total=")[1]) / 1e6
    for name in ("a1", "b1"):
        for line in named[name].succeed("cat /proc/diskstats").splitlines():
            f = line.split()
            if f[2] == "vdb":
                out[f"{name} disk requests"] = int(f[3]) + int(f[7])
                out[f"{name} disk waits"] = (int(f[6]) + int(f[10])) / 1e3
        busy = named[name].succeed("head -1 /proc/stat").split()
        out[f"{name} idle"], out[f"{name} stolen"] = int(busy[4]) / 100, int(busy[8]) / 100
    with open("/proc/stat") as stat:
        for line in stat:
            if line[:3] == "cpu" and line[3:4].isdigit():
                f = line.split()
                side = "host a1's" if int(f[0][3:]) < 2 else "host others'"
                out[f"{side} idle"] = out.get(f"{side} idle", 0) + int(f[4]) / 100
    return out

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


# too late already: which stripes wait, where their pieces are, what every box
# was sent of them since the start, and when they are rebuilt after all
def explain(name, others, lost, at):
    def missing():
        return lost - set().union(*(pieces(n) for n in others))

    for p in sorted(missing()):
        stripe = p.rsplit(".", 1)[0]
        print(f"NOT REBUILT {p}: now", {n: sorted(x.rsplit(".", 1)[1] for x in pieces(n) if x.startswith(stripe + ".")) for n in named},
              "sent earlier", {n: sorted(x.rsplit(".", 1)[1] for x in first_sent[n] if x.startswith(stripe + ".")) for n in named})
    left = missing()
    until = time.time() + 1000
    while left and time.time() < until:
        time.sleep(5)
        for p in sorted(left - (still := missing())):
            print(f"NOT REBUILT {p}: there {time.time() - at:.0f} s after the loss, {time.time() - first_lost[0]:.0f} s after the first loss")
        left = still
    print("NOT REBUILT at the end:", sorted(left))


# every piece a box was seen with while the first lost one was away
first_sent: dict[str, set[str]] = {n: set() for n in named}
first_lost: list[float] = []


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
        first = not first_lost
        if first:
            first_lost.append(at)
        before = {n: pieces(n) for n in others}
        while not lost <= elsewhere():
            if time.time() - at >= REBUILD:
                explain(name, others, lost, at)
                raise AssertionError("the lost box's pieces were not rebuilt within a rebuild's lease")
            time.sleep(1)
        rebuilt[name] = time.time() - at
        if first:
            for n in others:
                first_sent[n] = {p for p in pieces(n) - before[n] if p in lost}
        print(f"{name} lost: {len(lost)} pieces rebuilt in {rebuilt[name]:.0f} s")

    return lost_it


# two computers holding all the room the box offers, each with QEMU's own
# 256 MiB on top (core/compute/box, qemu.rs)
def computers(cpu, disk):
    mib, theirs = room["memoryMiB"] // 2 - 256, room["cpuMillis"] // 2000
    a1.succeed("mkdir -p /data/computers", "systemctl stop 'commonty-computer-*' 2>/dev/null || true")
    if not cpu and not disk:
        return
    for i in range(2):
        a1.succeed(
            f"systemd-run --collect --unit=commonty-computer-{i} --slice=commonty-computers.slice --property=OOMScoreAdjust=600 "
            f"--property=MemoryMax={(mib + 256) << 20} --property=CPUQuota={theirs * 100}% "
            f"/run/current-system/sw/bin/python3 /etc/computer.py {mib} {theirs if cpu else 0} {f'/data/computers/{i}' if disk else 'none'}"
        )
        a1.wait_until_succeeds(f"journalctl _SYSTEMD_INVOCATION_ID=$(systemctl show -P InvocationID commonty-computer-{i}) -o cat | grep -q 'holds all of it'", timeout=120)


print(a1.succeed("free -m; systemctl show commonty.slice commonty-storage.slice commonty-computers.slice -p Id -p MemoryMin -p MemoryMax -p CPUWeight -p IOWeight; nproc; cat /sys/block/vdb/queue/scheduler"))


# one device's whole round, a new file to its last byte on the other device
def a_round(took):
    return sum(t[len(t) // 2] for t in took.values())


def weights(storage, theirs):
    for which, weight in [("storage", storage), ("computers", theirs)]:
        a1.succeed(f"systemctl set-property --runtime commonty-{which}.slice CPUWeight={weight} IOWeight={weight}")


def waits(kind):
    return waited[kind][0] / waited[kind][1]


load("first", 30)
if nix["part"] == "round":
    # Blocks of three files a device, with computers and without, turn about: the
    # two of a pair have about as many files stored, and which of them comes
    # first changes from pair to pair
    pairs: list[float] = []
    was = alive()
    for i, order in enumerate([(False, True), (True, False)] * 3):
        whole: dict[bool, float] = {}
        for full in order:
            computers(full, full)
            took, bad = load(f"{'with' if full else 'without'}-{i}", files=3)
            assert not bad, bad
            whole[full] = a_round(took)
        pairs.append(whole[True] / whole[False])
        print(f"pair {i}: {whole[True]:.1f} s beside computers, {whole[False]:.1f} s without: {pairs[-1]:.2f} times")
    kept = statistics.median(pairs)
    # the fault this must show: computers before storage
    computers(True, True)
    weights(1, 10000)
    load("fault", 60)
    print(f"a round: {kept:.2f} times, the middle of {[round(p, 2) for p in pairs]}")
    print("storage waited for a processor, of the time:", {k: round(waits(k), 2) for k in waited})
    assert kept <= 2, pairs
    assert waits("with") < 0.25, waited
    assert waits("fault") > 0.25, "computers before storage, and nothing here noticed"
    assert alive() == was, (was, alive())
else:
    # each of two boxes lost once beside computers and once without them; "bare"
    # is the first two of these losses with no computers at all
    LOSSES = {"rebuild": [("b1", False), ("b2", True), ("b1", True), ("b2", False)], "bare": [("b1", False), ("b2", False)]}
    took_by: dict[bool, list[float]] = {False: [], True: []}
    was = alive()
    for i, (name, full) in enumerate(LOSSES[nix["part"]]):
        with subtest(f"{name} lost {'beside computers' if full else 'without computers'}"):
            computers(full, full)
            earlier = grants()
            _, bad = load(f"{'with' if full else 'without'}-{i}", 60, lose(name))
            assert not bad, bad
            took_by[full].append(rebuilt[name])
            by = grants()
            for g in earlier:
                if g in by:
                    by.remove(g)
            print("rebuilds by box:", {n: by.count(b["key"]) for n, b in boxes.items()})
            if full:
                assert boxes["a1"]["key"] in by, "the full box rebuilt nothing: this proves nothing of it"
            named[name].succeed("systemctl reset-failed commonty-storage 2>/dev/null || true", "systemctl start commonty-storage")
            named[name].wait_for_open_port(7480)
            cloud.wait_until_succeeds(f"test $(journalctl -u storage-worker | grep -c 'connected ') -ge {5 + i}", timeout=120)
            laptop.succeed("commonty-storage sync")
    print("rebuilds, beside computers and without:", took_by)
    if took_by[True]:
        ratio = sum(took_by[True]) / sum(took_by[False])
        print(f"rebuild of a lost box: {took_by[True]} s beside computers, {took_by[False]} s without: {ratio:.2f} times")
        print("storage waited for a processor, of the time:", {k: round(waits(k), 2) for k in waited})
        assert ratio <= 2, took_by
        assert waits("with") < 0.25, waited
    assert alive() == was, (was, alive())
events = a1.succeed("cat /sys/fs/cgroup/commonty.slice/commonty-storage.slice/memory.events")
print(events, a1.succeed("free -m; systemctl show commonty-storage.slice -p MemoryPeak -p MemoryMax"))
print(a1.execute("journalctl -k -u systemd-oomd -o cat --no-pager | grep -iE 'killed|out of memory'")[1])
assert "oom_kill 0" in events.splitlines(), events
