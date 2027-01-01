# Files from a laptop over two boxes in one home, one with four data disks:
# at 2+1 each box takes a piece before either takes a second, and no disk ever
# holds two of a stripe. A disk pulled out loses only its pieces; the files
# still read, and repair puts each lost piece on a disk holding none of it.
import json
import time
from typing import Any, cast

named = {"a1": a1, "a2": a2}
boxes = cast(dict[str, dict[str, Any]], nix["boxes"])
relay = str(nix["relay"])
owner = str(nix["owner"])
tpm: dict[str, str] = {}
# a1's stores: its first disk, then a pool a disk (data<i>)
stores = {"a1": ["/data/storage"] + [f"/disks/data{i}/storage" for i in range(3)], "a2": ["/data/storage"]}


def spec(name):
    b = boxes[name]
    vouch = tpm[name].replace("+", "-").replace("/", "_").rstrip("=")
    return f"'net:{b['key']}?direct=http://{b['ip']}:7480&relay={relay}&tpm={vouch}'"


def until(what, check, timeout=240):
    end = time.time() + timeout
    while time.time() < end:
        if check():
            return
        time.sleep(3)
    raise Exception(f"timed out: {what}")


# each store's pieces of the owner, by stripe: {(box, disk): {stripe: {piece}}}
def held():
    out: dict[tuple[str, int], dict[str, set[str]]] = {}
    for name, dirs in stores.items():
        for d, path in enumerate(dirs):
            found = named[name].succeed(
                f"cd {path}/o/{owner} 2>/dev/null && timeout 10 find pieces -type f 2>/dev/null || true"
            )
            by: dict[str, set[str]] = {}
            for p in found.split():
                stripe, piece = p.rsplit(".", 1)
                by.setdefault(stripe, set()).add(piece)
            out[(name, d)] = by
    return out


def fresh_read(n):
    env = f"COMMONTY_STORAGE_DIR=/tmp/reader{n}"
    laptop.succeed(f"{env} commonty-storage sync")
    laptop.succeed(f"{env} commonty-storage get movie /tmp/out-movie", "cmp /tmp/movie /tmp/out-movie")


def device(d):
    env = f"COMMONTY_STORAGE_DIR={d}"
    laptop.succeed(f"echo {nix['recovery']} | {env} commonty-storage init --recover -")
    laptop.succeed(f"{env} commonty-storage worker {nix['workerKey']}")
    for name, b in boxes.items():
        laptop.succeed(
            f"{env} commonty-storage boxes add {spec(name)} "
            f"--region {b['region']} --home {b['homeName']} --name {name}"
        )
    # as `init --recover` says: add the boxes, then sync. The sync puts this
    # device in the account and gives that to the Worker, which says where
    # boxes are only to keys it knows; nothing is placed on an unlocated box
    laptop.succeed(f"{env} commonty-storage sync")
    # the owner pins each box's home (one house here)
    for name in boxes:
        laptop.succeed(f"{env} commonty-storage protect-home {name} NA-US-northeast house")


start_all()
for name, m in named.items():
    m.wait_for_unit("test-tpm-key.service")
    m.wait_for_unit("test-pool.service")
    tpm[name] = m.succeed("cat /var/lib/commonty/box-key.spki").strip()
worker_boxes = json.dumps({n: {"tpm": t} for n, t in tpm.items()})
cloud.succeed(f"echo BOXES='{worker_boxes}' > /run/storage-worker.env", "systemctl start storage-worker")
cloud.wait_for_open_port(8787)
for m in named.values():
    m.succeed("systemctl start commonty-storage")
    m.wait_for_open_port(7480)
cloud.wait_until_succeeds("test $(journalctl -u storage-worker | grep -c 'connected ') -ge 2", timeout=120)

with subtest("a box serves every data disk it has, each its own store"):
    a1.wait_until_succeeds("journalctl -u commonty-storage | grep -q 'serving 4 disk'")
    a2.wait_until_succeeds("journalctl -u commonty-storage | grep -q 'serving 1 disk'")
    for i in range(3):
        a1.succeed(f"test -f /disks/data{i}/storage/commonty-box")

with subtest("each box takes a piece before either takes a second, never two on a disk"):
    laptop.succeed("head -c 20000000 /dev/urandom > /tmp/movie")
    device("/root/.local/share/commonty-storage")
    for n in range(1, 4):
        device(f"/tmp/reader{n}")
    # every box answers and is where the Worker signed it is (one home),
    # before anything is placed: a box just started can take a few seconds
    laptop.wait_until_succeeds(
        # synced again with every box answering, so the device's account is
        # confirmed and a box's later absence cannot leave it unknown
        "commonty-storage sync >/dev/null 2>&1; commonty-storage status 2>&1 | tee /dev/stderr"
        " | grep -c 'box a[12] (NA-US-northeast / .*): up' | grep -qx 2",
        timeout=120,
    )
    laptop.succeed("commonty-storage put /tmp/movie movie", "commonty-storage sync")
    # one home is never enough for home-loss protection: best effort, and said so
    assert "BEST EFFORT" in laptop.succeed("commonty-storage status")
    now = held()
    stripes = {s for by in now.values() for s in by}
    assert stripes, now
    for s in stripes:
        on = {k: by[s] for k, by in now.items() if s in by}
        # three pieces, one a disk
        assert all(len(p) == 1 for p in on.values()), (s, on)
        assert len(on) == 3, (s, on)
        # both boxes hold one: a2 its only disk, a1 two of its four
        assert ("a2", 0) in on, (s, on)
        assert sum(1 for k in on if k[0] == "a1") == 2, (s, on)
    fresh_read(1)

with subtest("a disk pulled out: its pieces only are lost, the files read, repair puts them back"):
    # the a1 data disk holding the most pieces; its drive taken away
    first = held()
    gone = max(range(1, 4), key=lambda d: sum(len(p) for p in first[("a1", d)].values()))
    lost = first[("a1", gone)]
    assert lost, first
    blocks = a1.send_monitor_command("info block")
    drive = next(l.split(":")[0].split()[0] for l in blocks.splitlines() if f"empty{gone}.qcow2" in l)
    # written to as it goes, as a box's disk is: a write that waits for the disk
    # waits for ever, and the box's other disks may not wait with it
    a1.succeed(f"systemd-run --unit writes -p TimeoutStopSec=5s python3 /etc/disk-writes.py {gone}")
    a1.wait_until_succeeds("test $(journalctl -u writes | grep -c 'written 20') -ge 1", timeout=60)
    a1.send_monitor_command(f"drive_del {drive}")
    # ZFS notices on its next I/O, made in the background: nothing here waits on that disk
    # (in a unit of its own, as a service writing there would be: stopped as one)
    a1.succeed(
        f"systemd-run --unit poke -p TimeoutStopSec=5s sh -c "
        f"'dd if=/dev/urandom of=/disks/data{gone - 1}/poke bs=1M count=4 conv=fsync; zpool scrub data{gone - 1}'"
    )
    a1.wait_until_succeeds(
        f"timeout 10 zpool status -x data{gone - 1} | grep -qE 'SUSPENDED|UNAVAIL|FAULTED|suspended'", timeout=120
    )
    a1.succeed("systemctl is-active commonty-storage")
    time.sleep(8)
    look = (
        "p=$(systemctl show -p MainPID --value commonty-storage); for q in $p $(pgrep -f 'commonty-retention serve'); do "
        "echo == $q $(tr '\\0' ' ' < /proc/$q/cmdline | cut -c1-120); for t in /proc/$q/task/*; do "
        "echo \"-- ${t##*/} $(cat $t/comm) $(grep State $t/status) $(cat $t/wchan)\"; "
        "grep -qE 'State:.*D' $t/status && cat $t/stack; done; done; echo w > /proc/sysrq-trigger; true"
    )
    print("PROBE 1", a1.succeed(look))
    for i in range(4):
        got = a1.execute(f"timeout -s KILL 10 find /disks/data{i - 1 if i else 0}/storage /data/storage >/dev/null 2>&1; echo $?", timeout=30)
        print("PROBE find", i, got)
    began = time.monotonic()
    print("PROBE sync", laptop.execute("COMMONTY_STORAGE_DIR=/tmp/reader2 timeout 60 commonty-storage sync 2>&1"), time.monotonic() - began)
    print("PROBE 2", a1.succeed(look))
    p = "$(systemctl show -p MainPID --value commonty-storage)"
    print("PROBE gdb", a1.execute(f"timeout -s KILL 90 gdb -p {p} -batch -ex 'thread apply all bt 40' 2>&1 | grep -vE 'New LWP|warning'", timeout=120))
    print("PROBE gdb2", a1.execute("timeout -s KILL 90 gdb -p $(pgrep -f 'commonty-retention serve' | head -1) -batch -ex 'thread apply all bt 40' 2>&1 | grep -vE 'New LWP|warning'", timeout=120))
    print("PROBE writes", a1.execute("journalctl -u writes | tail -5"))
    assert time.monotonic() - began < 30, "the box stalled"
    fresh_read(2)
    del stores["a1"][gone]
    stores["a1"].insert(gone, "/nonexistent")

    def rebuilt():
        now = held()
        for s, p in lost.items():
            others = [k for k, by in now.items() if k != ("a1", gone) and s in by]
            got = set().union(*(now[k][s] for k in others)) if others else set()
            if not p <= got:
                return False
        return True

    until("repair onto the disks left", rebuilt, timeout=300)
    now = held()
    for s in lost:
        on = {k: by[s] for k, by in now.items() if s in by}
        assert all(len(p) == 1 for p in on.values()), (s, on)
    fresh_read(3)

with subtest("the box with the dead disk shuts down as any box does"):
    started = time.monotonic()
    a1.shutdown()
    took = time.monotonic() - started
    # every wait on the dead disk is bounded: a stuck stop, the last sync, the
    # last kill (systemd-shutdown), each in its own timeout
    assert took < 60, f"shutdown took {took:.0f} s"
