# The network speed targets of docs/design/storage.md, measured on the
# machines of storage.nix and checked against yardsticks measured in the same
# VMs (VM networks are not gigabit, and machines differ):
#   reading from boxes in the house: what the network allows, against plain
#     TCP from the same box;
#   a movie starting: under a second, from boxes in the house and through
#     the relay ("anywhere");
#   a device back after a week away: caught up within seconds, files aside.
# Each is measured three times; the numbers go in storage/BENCHMARKS.md.
import json
import time

named = {"a1": a1, "a2": a2, "b1": b1, "b2": b2}
boxes = nix["boxes"]
relay = str(nix["relay"])
tpm: dict[str, str] = {}
results: dict[str, list[float]] = {}

# the thresholds, generous so a busy machine does not fail them
HOUSE_SHARE = 0.4  # of plain TCP from the same box (0.8 measured)...
HOUSE_FLOOR = 55.0  # ...or half a gigabit house's 110 MB/s, whichever is lower
MOVIE_START = 1.0  # seconds, first 64 KB from the middle of a large file
CATCH_UP = 10.0  # seconds, a week of another device's changes, files aside
WEEK = 7 * 100  # changes in a week: a hundred a day


def spec(name):
    b = boxes[name]
    direct = f"direct=http://{b['ip']}:7480&" if b["home"] == 1 else ""
    vouch = tpm[name].replace("+", "-").replace("/", "_").rstrip("=")
    return f"'net:{b['key']}?{direct}relay={relay}&tpm={vouch}'"


def device(d, which):
    env = f"COMMONTY_STORAGE_DIR={d}"
    laptop.succeed(f"echo {nix['recovery']} | {env} commonty-storage init --recover - --name {d.rsplit('/', 1)[1]}")
    laptop.succeed(f"{env} commonty-storage worker {nix['workerKey']}")
    for name in which:
        b = boxes[name]
        laptop.succeed(
            f"{env} commonty-storage boxes add {spec(name)} "
            f"--region {b['region']} --home {b['homeName']} --name {name}"
        )
    return env


def timed(cmd):
    t = time.monotonic()
    laptop.succeed(cmd)
    return time.monotonic() - t


# seconds a command takes on the laptop, timed there (no driver round trip)
def laptop_time(cmd):
    out = laptop.succeed(
        "python3 -c 'import subprocess, sys, time; t = time.monotonic(); "
        "subprocess.run(sys.argv[1], shell=True, check=True, stdout=subprocess.DEVNULL); "
        f"print(time.monotonic() - t)' \"{cmd}\""
    )
    return float(out.strip().splitlines()[-1])


def note(what, value):
    results.setdefault(what, []).append(value)
    print(f"{what}: {value:.3f}")


start_all()
for name, m in named.items():
    m.wait_for_unit("test-tpm-key.service")
    m.wait_for_unit("test-pool.service")
    tpm[name] = m.succeed("cat /var/lib/commonty/box-key.spki").strip()
owner = str(nix["owner"])
worker_boxes = json.dumps({n: {"tpm": t} for n, t in tpm.items()})
# the owner is a member of the users log, which boxes and Worker read
cloud.succeed(
    f"echo BOXES='{worker_boxes}' > /run/storage-worker.env",
    "systemctl start storage-worker",
)
cloud.wait_for_open_port(8787)
for m in named.values():
    m.succeed("systemctl start commonty-storage")
    m.wait_for_open_port(7480)
cloud.wait_until_succeeds("test $(journalctl -u storage-worker | grep -c 'connected ') -ge 4", timeout=120)

MB = 1_000_000
size = 256 * MB
laptop.succeed(f"head -c {size} /dev/urandom > /tmp/movie")

with subtest("the yardstick: plain TCP from a box in the house"):
    # it sends to a caller that asks with "go" (a port probe asks nothing)
    a1.succeed(
        "systemd-run --unit yardstick $(command -v python3) -c 'import socket\n"
        "s = socket.create_server((\"0.0.0.0\", 7499))\n"
        "while True:\n"
        "    c, _ = s.accept()\n"
        "    if c.recv(2) == b\"go\":\n"
        "        b = bytes(1 << 20)\n"
        "        for _ in range(%d): c.sendall(b)\n"
        "    c.close()'" % (size // (1 << 20))
    )
    a1.wait_for_open_port(7499)
    for i in range(3):
        secs = float(laptop.succeed(
            "python3 -c 'import socket, time\n"
            "s = socket.create_connection((\"%s\", 7499))\n"
            "t = time.monotonic()\n"
            "s.sendall(b\"go\")\n"
            "while s.recv(1 << 20): pass\n"
            "print(time.monotonic() - t)'" % boxes["a1"]["ip"]
        ).strip())
        note("plain TCP from a box in the house, MB/s", (size // (1 << 20)) * (1 << 20) / MB / secs)
    a1.succeed("systemctl stop yardstick")

with subtest("files in the house: saved to the two boxes there, read by devices that never saw them"):
    house = device("/tmp/house", ["a1", "a2"])
    # the owner pins the boxes' home (an enrollment fact, never the
    # Worker's), on this device; the owner's other devices take the pins
    # from the boxes
    laptop.succeed(f"{house} commonty-storage sync")
    for name in ["a1", "a2"]:
        laptop.succeed(f"{house} commonty-storage protect-home {name} NA-US-northeast house1")
    laptop.succeed(f"{house} commonty-storage put /tmp/movie movie", f"{house} commonty-storage sync")
    for i in range(3):
        r = device(f"/tmp/house-reader{i}", ["a1", "a2"])
        laptop.succeed(f"{r} commonty-storage sync")
        # a movie starting: 64 KB from the middle, from the command's start
        at = size // 2 + i * 1_000_003
        note("a movie starting from boxes in the house, s",
             laptop_time(f"{r} commonty-storage get movie - --at {at} --len 65536"))
        secs = laptop_time(f"{r} commonty-storage get movie /tmp/out-movie")
        note("reading from boxes in the house, MB/s", size / MB / secs)
        laptop.succeed("cmp /tmp/movie /tmp/out-movie", "rm /tmp/out-movie")

with subtest("a movie starting through the relay, from boxes in the other home"):
    # devices set up from the recovery key that reach only the other home's
    # boxes, through the relay: they join the newest account (the Worker's)
    # and save and read through the relay alone
    away = device("/tmp/away", ["b1", "b2"])
    readers = [device(f"/tmp/away-reader{i}", ["b1", "b2"]) for i in range(3)]
    laptop.succeed("head -c 64000000 /dev/urandom > /tmp/film")
    out = laptop.succeed(f"{away} commonty-storage put /tmp/film film 2>&1", f"{away} commonty-storage sync")
    assert "not reached a box" not in out, out
    # the house devices are still in the account: nobody was dropped
    listed = laptop.succeed(f"{away} commonty-storage devices")
    assert "house" in listed, listed
    for i, r in enumerate(readers):
        laptop.succeed(f"{r} commonty-storage sync")
        at = 32_000_000 + i * 1_000_003
        note("a movie starting through the relay, s",
             laptop_time(f"{r} commonty-storage get film - --at {at} --len 65536"))
        secs = laptop_time(f"{r} commonty-storage get film /tmp/out-film")
        note("reading through the relay, MB/s", 64 / secs)
        laptop.succeed("cmp /tmp/film /tmp/out-film", "rm /tmp/out-film")

with subtest("a device back after a week away catches up within seconds, files aside"):
    phone = device("/tmp/phone", ["a1", "a2"])
    laptop.succeed(f"{phone} commonty-storage sync")
    # the phone took the owner's home pins from the boxes, and the house's
    # recovery commits are admitted (best effort: one home). The phone,
    # recovered from the key, needs protected admission, which one home
    # cannot give: its saves wait, by design (storage-retention-protocol.md).
    # A build without home-loss protection (src/protection.rs) keeps no
    # retention on the boxes and makes no recovery commit at all
    laptop.succeed("test -e /tmp/phone/recovery-homes")
    if a1.execute("test -d /data/storage/.retained-v1")[0] == 0:
        laptop.succeed("grep -q best-effort /tmp/house/recovery-flush-seq")
    else:
        laptop.succeed("test ! -e /tmp/house/recovery-flush-seq")
    for week in range(3):
        # a week of the house device's changes: new files, new versions, deletions
        laptop.succeed(
            f"for i in $(seq 1 {WEEK}); do "
            f"  echo \"week {week} change $i\" > /tmp/change; "
            f"  if [ $((i % 10)) -eq 0 ]; then {house} commonty-storage rm notes/w{week}-$(((i - 1) % 300)) >/dev/null; "
            f"  else {house} commonty-storage put --no-upload /tmp/change notes/w{week}-$((i % 300)) >/dev/null; fi; "
            "done",
        )
        # timed, not limited: a person who worked offline waits for this one
        note("the sync after a week of one's own changes, s",
             laptop_time(f"{house} commonty-storage sync"))
        note("a device back after a week away catches up, s",
             laptop_time(f"{phone} commonty-storage sync"))
        mine = laptop.succeed(f"{phone} commonty-storage ls | wc -l").strip()
        theirs = laptop.succeed(f"{house} commonty-storage ls | wc -l").strip()
        assert mine == theirs, (mine, theirs)

print(json.dumps(results, indent=1))
tcp = max(results["plain TCP from a box in the house, MB/s"])
house_read = max(results["reading from boxes in the house, MB/s"])
want = min(HOUSE_SHARE * tcp, HOUSE_FLOOR)
assert house_read >= want, f"reading from the house {house_read:.0f} MB/s, wanted {want:.0f} (plain TCP {tcp:.0f})"
for what in ["a movie starting from boxes in the house, s", "a movie starting through the relay, s"]:
    assert max(results[what]) < MOVIE_START, (what, results[what])
assert max(results["a device back after a week away catches up, s"]) < CATCH_UP, results
