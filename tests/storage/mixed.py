# Mixed releases (docs/design/addresses.md): two boxes of the released 0.46
# and two of this release, first under the released storage Worker, then
# under this one with the same rows, then updated in place one at a time.
# In each state every box in turn is lost and its pieces are rebuilt by
# whichever kind of box the rule picks: under either Worker both kinds must
# have rebuilt some, each lease named as its holder names it, and every file
# reads. All that time no box of this release passes the Cloudflare relay's
# budget (core/storage/net/src/relay_budget.rs, BOX).
import json
import re
import time
from typing import Any, cast

named = {"a1": a1, "a2": a2, "b1": b1, "b2": b2}
boxes = cast(dict[str, dict[str, Any]], nix["boxes"])
relay = str(nix["relay"])
owner = str(nix["owner"])
older = set(cast(list[str], nix["older"]))
by_key = {b["key"]: n for n, b in boxes.items()}
tpm: dict[str, str] = {}
# the relay's cap for a box, a minute (relay_budget.rs, BOX)
MINUTE = 10


def until(what, check, timeout=300):
    end = time.time() + timeout
    while time.time() < end:
        if check():
            return
        time.sleep(3)
    told()
    for n, m in named.items():
        print(n, m.execute("journalctl -u commonty-storage --no-pager | tail -25")[1])
    print(cloud.execute("journalctl -u storage-worker --no-pager | tail -40")[1])
    raise Exception(f"timed out: {what}")


# what each box holds and last said, and its asks of each other box by the
# relay: the last answer, and every ask in vain since with the time it is held
# back for after it (core/storage/net/src/backoff.rs), in seconds from now
def told():
    for n, m in named.items():
        held = m.execute(f"cd /data/storage/o/{owner} && find pieces -type f | sort")[1].split()
        print(f"{n} ({'0.46' if n in older else 'new'}) holds {len(held)} pieces: {' '.join(held)}")
        print(n, "last round:", m.execute("cat /var/lib/storage-key/last-round.json")[1])
        print(n, "pieces unheard of:", m.execute("find / -xdev -name repair-quiet.json -exec cat {} +")[1])
    asks = json.loads(cloud.execute("curl -sf http://127.0.0.1:8787/test/asks")[1] or "[]")
    now = float(cloud.succeed("date +%s.%N"))
    for n, b in boxes.items():
        for other, o in boxes.items():
            its = [a for a in asks if a["by"] == b["ip"] and a["to"] == o["key"]]
            good = [a["at"] for a in its if a["status"] == 200]
            vain = [a for a in its if not good or a["at"] > good[-1]]
            if not vain:
                continue
            holds = [min(30 * 2**i, 1800) for i in range(len(vain))]
            print(
                f"{n} asked {other} by the relay: last answer {f'{good[-1] - now:.0f} s' if good else 'never'}; in vain since "
                + ", ".join(f"{a['at'] - now:.0f} s ({a['status']}, held {h} to {min(h * 3 // 2, 1800)} s)" for a, h in zip(vain, holds, strict=True))
            )


def spec(name):
    b = boxes[name]
    vouch = tpm[name].replace("+", "-").replace("/", "_").rstrip("=")
    return f"'net:{b['key']}?direct=http://{b['ip']}:7480&relay={relay}&tpm={vouch}'"


def device(d, recovery, program="commonty-storage"):
    env = f"COMMONTY_STORAGE_DIR={d}"
    laptop.succeed(f"echo {recovery} | {env} {program} init --recover -")
    laptop.succeed(f"{env} {program} worker {nix['workerKey']}")
    for name, b in boxes.items():
        laptop.succeed(f"{env} {program} boxes add {spec(name)} --region {b['region']} --home {b['homeName']} --name {name}")
    laptop.succeed(f"{env} {program} sync")
    return env


def pieces(name):
    out = named[name].succeed(f"cd /data/storage/o/{owner} 2>/dev/null && find pieces -type f || true")
    return set(out.split())


def leases():
    return json.loads(laptop.succeed(f"commonty-storage fleet status --worker {relay}"))["leases"]


def relayed():
    return json.loads(cloud.succeed("curl -sf http://127.0.0.1:8787/test/relayed"))


def run_worker(version):
    cloud.succeed(
        "systemctl stop storage-worker",
        f"echo {nix['workers'][version]} > /run/storage-worker.version",
        "systemctl start storage-worker",
    )
    cloud.wait_for_open_port(8787)
    up = [n for n, m in named.items() if m.execute("systemctl is-active commonty-storage")[0] == 0]
    for n in up:
        cloud.wait_until_succeeds(f"journalctl -u storage-worker _SYSTEMD_INVOCATION_ID=$(systemctl show -p InvocationID --value storage-worker) | grep -q 'connected {boxes[n]['key'][:12]}'", timeout=180)


files: list[str] = []


def put(n):
    for _ in range(n):
        f = f"file{len(files)}"
        laptop.succeed(f"head -c 400000 /dev/urandom > /tmp/{f}", f"commonty-storage put /tmp/{f} {f}")
        files.append(f)
    laptop.succeed("commonty-storage sync")


def all_read():
    for f in files:
        laptop.succeed(f"commonty-storage get {f} /tmp/out", f"cmp /tmp/{f} /tmp/out")
    laptop.succeed(f"{theirs} commonty-storage get theirs /tmp/out", "cmp /tmp/theirs /tmp/out")


# one box lost: every piece it held is on another within the deadline, and
# the leases that say who did it, each as its kind of box names a piece
def lose(name, worker):
    before = {k: len(v["grants"]) for k, v in leases().items()}
    lost = pieces(name)
    named[name].succeed("systemctl stop commonty-storage")
    rest = [n for n in named if n != name]
    # A box the relay alone reaches is asked again 3 hours after its last answer,
    # 180 s here (resource.rs, ROOM_EVERY); that ask in vain is the silence a
    # rebuild waits for. But an ask in vain holds back the next one, in real
    # seconds (backoff.rs), and other asks can come first. So at the longest:
    #   315 s  three holds before that ask: 45 + 90 + 180
    #   360 s  the hold after it, before the ask that finds the box silent
    #   120 s  two rounds, up to 60 s each with direct routes that time out
    # is 795 s
    until(f"the pieces of {name} rebuilt", lambda: lost <= set().union(*(pieces(n) for n in rest)), timeout=800)
    did: set[str] = set()
    for lease, e in leases().items():
        if len(e["grants"]) > before.get(lease, 0):
            by = by_key[e["grants"][-1]["box"]]
            did.add("old" if by in older else "new")
            assert ("." in lease) == (worker == "old" or by in older), (worker, by, lease)
    # the test's own stops and starts are no failures: a box's five starts an
    # hour (memory.nix) are for those
    # systemd lets go of a stopped unit that did not fail: nothing to reset then
    named[name].succeed(
        "systemctl reset-failed commonty-storage || ! systemctl is-failed --quiet commonty-storage",
        "systemctl start commonty-storage",
    )
    named[name].wait_for_open_port(7480)
    laptop.succeed("commonty-storage sync")
    return did


def settled():
    # every box had a round lately, and none finds anything missing
    for m in named.values():
        said = m.succeed("journalctl -u commonty-storage --no-pager -o cat --since -20s | grep 'repair (disk' || true")
        if not said.strip() or re.search(r"(waiting|stuck) [1-9]", said):
            return False
    return True


def lost_in_turn(worker, kinds, which=None):
    start, at = relayed(), time.time()
    did: set[str] = set()
    for name in which or named:
        did |= lose(name, worker)
        until(f"quiet after {name}", settled)
    # which of a stripe's boxes rebuilds a piece is the rule's to pick: more
    # files until each kind here has been picked
    for _ in range(8):
        if did >= kinds:
            break
        put(4)
        did |= lose("b1", worker)
        until("quiet again", settled)
    assert did >= kinds, (worker, did)
    all_read()
    minutes = (time.time() - at) / 60 + 1
    for n, b in boxes.items():
        sent = relayed().get(b["ip"], 0) - start.get(b["ip"], 0)
        print(f"{worker} Worker, {n} ({'0.46' if n in older else 'new'}): {sent} relay frames in {minutes:.0f} minutes")
        if n not in older:
            assert sent <= MINUTE * minutes, f"{n} passed the relay's budget: {sent} frames"


for m in [*named.values(), cloud, laptop]:
    m.start()
for name, m in named.items():
    m.wait_for_unit("test-tpm-key.service")
    m.wait_for_unit("test-pool.service")
    tpm[name] = m.succeed("cat /var/lib/commonty/box-key.spki").strip()
worker_boxes = json.dumps({n: {"tpm": t} for n, t in tpm.items()})
cloud.succeed(f"echo BOXES='{worker_boxes}' > /run/storage-worker.env")
run_worker("old")
for name, m in named.items():
    m.succeed("systemctl start commonty-storage")
    m.wait_for_open_port(7480)
cloud.wait_until_succeeds("test $(journalctl -u storage-worker | grep -c 'connected ') -ge 4", timeout=120)


# the four joined one after another, so the first read a list without the
# last: nobody restarts anything, each reads the list again in its own time
def all_listed():
    return all(
        all(b["key"] in m.succeed("cat /var/lib/storage-key/boxes-list 2>/dev/null || true") for b in boxes.values())
        for m in named.values()
    )


until("every box has every other on its list", all_listed)

with subtest("devices of both releases keep files on boxes of both"):
    device("/root/.local/share/commonty-storage", nix["recovery"])
    theirs = device("/tmp/other", nix["other_recovery"], "/etc/older/bin/commonty-storage")
    laptop.succeed(
        "head -c 2000000 /dev/urandom > /tmp/theirs",
        f"{theirs} /etc/older/bin/commonty-storage put /tmp/theirs theirs",
        f"{theirs} /etc/older/bin/commonty-storage sync",
        f"{theirs} /etc/older/bin/commonty-storage get theirs /tmp/out",
        "cmp /tmp/theirs /tmp/out",
    )
    put(8)
    all_read()
    # each box's rounds reach every sibling, before any is lost
    until("every box sees its siblings", settled)

with subtest("the released Worker: boxes of both releases repair"):
    lost_in_turn("old", {"old", "new"})

with subtest("this Worker, deployed first: boxes of both releases repair"):
    run_worker("new")
    lost_in_turn("new", {"old", "new"})

for name in ("b2", "a1"):
    with subtest(f"{name} takes this release in place: nothing it held is lost"):
        held = pieces(name)
        out = named[name].execute("/etc/next/bin/switch-to-configuration test 2>&1")[1]
        named[name].succeed("systemctl start commonty-storage")
        named[name].wait_for_open_port(7480)
        assert "commonty-retention" in named[name].succeed("systemctl list-units --no-legend 'commonty-*'"), out
        older.discard(name)
        assert held <= pieces(name), held - pieces(name)
        until("quiet after the update", settled)
        lost_in_turn("new", {"new"} | ({"old"} if older else set()), which=["b1", name])
