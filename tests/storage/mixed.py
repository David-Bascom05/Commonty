# Mixed releases, as every rollout is: two boxes of the released 0.46
# and two of this release, first under the released storage Worker, then
# under this one with the same rows, then updated in place one at a time.
# In each state every box in turn is lost and its pieces are rebuilt, each
# once, by whichever kind of box the rule picks: under either Worker both
# kinds must have rebuilt some, and every file reads.
import base64
import json
import re
import struct
import time
from typing import Any, cast

named = {"a1": a1, "a2": a2, "b1": b1, "b2": b2}
boxes = cast(dict[str, dict[str, Any]], nix["boxes"])
relay = str(nix["relay"])
owner = str(nix["owner"])
other = str(nix["other_owner"])
older = set(cast(list[str], nix["older"]))
direct = bool(nix.get("direct"))
by_key = {b["key"]: n for n, b in boxes.items()}
tpm: dict[str, str] = {}


def until(what, check, timeout=300):
    end = time.time() + timeout
    while time.time() < end:
        if check():
            return
        time.sleep(3)
    for n, m in named.items():
        print(n, m.execute("journalctl -u commonty-storage --no-pager | tail -25")[1])
    print(cloud.execute("journalctl -u storage-worker --no-pager | tail -40")[1])
    raise Exception(f"timed out: {what}")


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


def pieces(name, whose=owner):
    out = named[name].succeed(f"cd /data/storage/o/{whose} 2>/dev/null && find pieces -type f || true")
    return set(out.split())


def rows():
    return [kv for o in json.loads(cloud.succeed("curl -sf http://127.0.0.1:8787/test/rows")) for kv in o]


# every owner's leases: <owner>:<name> to what the Worker keeps of it
def leases():
    return {k[6:]: v for k, v in rows() if k.startswith("lease:")}


# what every machine sent through the relay: frames by its address, and by
# "<address> <what it asks> <the box asked> <the answer>"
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


# the stripe records a box holds of an owner's: bundle -> (rev, [(piece, place, gen)])
# (core/storage/store/src/stripe.rs, Stripe::encode)
def records(name, whose):
    out = {}
    said = named[name].succeed(f"cd /data/storage/o/{whose}/stripes 2>/dev/null && for f in *; do base64 -w0 $f; echo; done || true")
    for line in said.split():
        b = base64.b64decode(line)
        if not b.startswith(b"commonty stripe v2"):
            continue
        at = 18 + 32 + 8 + 16
        for _ in range(2):
            at += 8 + 32 * struct.unpack_from("<Q", b, at)[0]
        rev, count = struct.unpack_from("<QQ", b, at + 96)
        out[b[18:50].hex()] = (rev, [struct.unpack_from("<QQQ", b, at + 112 + 24 * i) for i in range(count)])
    return out


# where the owner's newest signed record on a box keeps each piece of a stripe
# (stripe.rs, Keep::signed_part)
def kept_places(name, whose, bundle):
    said = named[name].succeed(f"cd /data/storage/o/{whose}/keep 2>/dev/null && for f in {bundle}.*; do base64 -w0 $f; echo; done || true")
    for line in said.split():
        b = base64.b64decode(line)
        if b.startswith(b"commonty keep v2"):
            rev, seen = struct.unpack_from("<QQ", b, 56)
            at = 72 + 8 * seen
            count = struct.unpack_from("<Q", b, at)[0]
            return rev, sorted(struct.unpack_from("<QQ", b, at + 8 + 16 * i) for i in range(count))
    return None


def kept(name, whose, bundle):
    k = kept_places(name, whose, bundle)
    return f"rev {k[0]} " + " ".join(f"{i}@{place_names.get(p, p)}" for i, p in k[1]) if k else "none"


place_names: dict[int, str] = {}


# who holds what of a stripe, by the files on each box and by its record
def show(bundle):
    for n in named:
        if named[n].execute("systemctl is-active commonty-storage")[0] != 0:
            print(f"    {n} is down")
        for whose in (owner, other):
            held = sorted(p.rsplit(".", 1)[-1] for p in pieces(n, whose) if bundle in p)
            rec = records(n, whose).get(bundle)
            if held or rec:
                listed = " ".join(f"{i}@{place_names.get(p, p)}/{g}" for i, p, g in sorted(rec[1])) if rec else "none"
                print(f"    {n} ({'0.46' if n in older else 'new'}) holds {held}, its record: rev {rec[0] if rec else '-'} {listed}; the owner's: {kept(n, whose, bundle)}")


# the newest rebuild said of each lease (the Worker keeps the last 8)
said_gen: dict[str, int] = {}
# what went wrong, said at the end: one run shows every order under both Workers
faults: list[str] = []
# expected to fail, until repair counts a box as free whose only piece of a
# stripe is a spare the owner's record does not keep: with no device syncing
# while a box was away, a piece rebuilt meanwhile stays on two boxes, and the
# next box lost finds no room for its own. In 0.46 too; no piece is lost by it
known_no_room: list[str] = []


# What the relay saw between a box that rebuilt at `at` and one that held the
# piece: its last two questions of how much room the other has, which a round
# begins with. (whether both were asked and had no answer, what to print). A
# box that is off is rebuilt around once two rounds in a row asked in vain
# (service.rs, silence); one is no loss, nor is a question never asked, nor an
# answer that came and was not taken
def two_rounds_missed(by, holder, at):
    heard = json.loads(cloud.succeed("curl -sf http://127.0.0.1:8787/test/heard"))
    asks = [h for h in heard if h[1] == boxes[by]["ip"] and h[3] == boxes[holder]["key"] and h[0] <= at * 1000]
    rooms = [h for h in asks if h[2] == 7][-2:]
    missed = [h for h in rooms if not (h[4] == 200 and h[5] == 0 and h[7])]
    said = [f"{h[0] / 1000 - at:+.0f} s: {h[4]}, said {h[5]}, {h[6]} ms" for h in rooms]
    other = [h[2:] for h in asks if h[2] != 7 and h[0] >= at * 1000 - 60_000][-6:]
    return len(missed) == 2, f"{by} last asked {holder}: {said}; other frames that failed or were slow: {other}"


# every rebuild since the last look, said once. One of a piece the lost box
# did not hold (`lost`: the names of those it did), or a second one for one
# lost box, is a fault, shown with who holds what and what the relay saw: a
# box took a request that failed for a lost piece. It is none when the relay
# saw the last two rounds ask a holder in vain; in one house the relay sees
# nothing of it, and it always is
missed_rounds: list[str] = []


def rebuilds(twice, lost=frozenset()):
    for lease, e in leases().items():
        for g in [g for g in e["grants"] if g["gen"] > said_gen.get(lease, 0)]:
            said_gen[lease] = g["gen"]
            twice[lease] = twice.get(lease, 0) + 1
            by = by_key[g["box"]]
            print(f"REBUILT {lease} by {by} ({'0.46' if by in older else 'new'}) onto {place_names.get(int(g['place']), g['place'])} gen {g['gen']}")
            name = lease.split(":")[-1]
            if twice[lease] > 1 or name not in lost:
                what = f"{name[:8]}{name[64:]} rebuilt by {by} ({'0.46' if by in older else 'new'}) with no loss, or again"
                onto = place_names.get(int(g["place"]))
                up = [n for n in named if named[n].execute("systemctl is-active commonty-storage")[0] == 0]
                holds = [n for n in up if n not in (by, onto) and any(p.endswith(name) for who in (owner, other) for p in pieces(n, who))] or [onto]
                saw = [two_rounds_missed(by, h, g["at"]) for h in holds if h]
                for _, said in saw:
                    print(f"  {said}")
                if not direct and saw and all(ok for ok, _ in saw):
                    missed_rounds.append(what)
                    print(f"  {what}: two rounds in a row had no answer")
                else:
                    faults.append(what)
                    print("  " + faults[-1])
                    show(name[:64])


# After a box is back, one of the two copies of each rebuilt piece goes: both
# owners' devices sync once with every box there, and each box drops its copy
# at its next round. Three syncs and two minutes at most, said how many it
# took; more is a fault, with who holds what
SYNCS = 3
CLEARED = 120


known_doubles: list[str] = []


# The one double that stays, a known fault (docs/design/storage.md): the
# owner's record keeps the piece on one box alone, and every other copy is on
# a higher one, which may not drop it. The box kept, or None for any other
def known_double(bundle, holders):
    keeps = {}
    for n in named:
        for whose in (owner, other):
            k = kept_places(n, whose, bundle)
            if k and k[0] > keeps.get("rev", (-1,))[0]:
                keeps["rev"] = k
    if "rev" not in keeps:
        return None
    _, record = keeps["rev"]
    at = None
    for piece in {i for i, _, _ in holders}:
        has = {p for i, p, _ in holders if i == piece}
        if len(has) < 2:
            continue
        keep = {p for i, p in record if i == piece}
        if len(keep) != 1 or not has - keep or min(has - keep) < min(keep):
            return None
        at = place_names.get(min(keep))
    return at


# `name` away while the owners' devices sync, and back
def turn_away(name):
    names = frozenset(p.split("/")[-1] for whose in (owner, other) for p in pieces(name, whose))
    rebuilds({})
    m = named[name]
    m.succeed("systemctl stop commonty-storage")
    laptop.succeed("commonty-storage sync", f"{theirs} /etc/older/bin/commonty-storage sync")
    m.succeed("systemctl start commonty-storage")
    m.wait_for_open_port(7480)
    laptop.succeed("commonty-storage sync", f"{theirs} /etc/older/bin/commonty-storage sync")
    until(f"quiet after {name}", settled)
    rebuilds({}, names)


def one_copy_each(name, again=True):
    began, twice = time.time(), {}
    for sync in range(1, SYNCS + 1):
        laptop.succeed("commonty-storage sync", f"{theirs} /etc/older/bin/commonty-storage sync")
        # two rounds of every box, and the slowest seen under load (20 s)
        for _ in range(7):
            newest: dict[str, tuple[int, list[tuple[int, int, int]]]] = {}
            for n in named:
                for whose in (owner, other):
                    for bundle, rec in records(n, whose).items():
                        if rec[0] > newest.get(bundle, (-1, []))[0]:
                            newest[bundle] = rec
            twice = {b: h for b, (_, h) in newest.items() if len({i for i, _, _ in h}) < len({(i, p) for i, p, _ in h})}
            if newest and not twice:
                print(f"one copy of each piece after {name}: {sync} sync(s), {time.time() - began:.0f} s")
                assert time.time() - began < CLEARED, "too slow"
                return
            time.sleep(5)
    lower = set()
    for bundle, holders in list(twice.items()):
        at = known_double(bundle, holders)
        if at:
            known_doubles.append(f"{bundle[:8]} on {at}")
            lower.add(at)
            twice.pop(bundle)
        else:
            print(f"  still on two boxes: a piece of {bundle}")
            show(bundle)
    if lower and again:
        for at in sorted(lower):
            turn_away(at)
        return one_copy_each(name, again=False)
    if not twice and not lower:
        return
    twice.update({at: [] for at in lower})
    faults.append(f"{len(twice)} stripe(s) with a piece on two boxes, {SYNCS} syncs after {name} was back")


# one box lost: every piece it held is on another within the deadline, each
# rebuilt once. `synced`: the owner's laptop syncs while the box is away
def lose(name, synced=True):
    rebuilds({})  # since the last box came back: none is due
    # every device knows every stripe the box holds before it goes: a device
    # looks at records it looked at before once an hour (client.rs,
    # KEEPS_AGAIN), which no clock here makes shorter. The writer starts again
    # at once; what it uploads from then on is not on the box
    if synced:
        laptop.succeed("systemctl stop loadw", f"{load} commonty-storage sync")
        laptop.succeed("commonty-storage sync", f"{theirs} /etc/older/bin/commonty-storage sync")
    before = {k: v["gen"] or 0 for k, v in leases().items()}
    lost = {who: pieces(name, who) for who in (owner, other)}
    named[name].succeed("systemctl stop commonty-storage")
    if synced:
        write_load()
    rest = [n for n in named if n != name]
    count: dict[str, int] = {}
    names = frozenset(p.split("/")[-1] for ps in lost.values() for p in ps)

    def missing():
        rebuilds(count, names)
        return {who: lost[who] - set().union(*(pieces(n, who) for n in rest)) for who in lost}

    try:
        # with no sync some are expected to find no room: what can be rebuilt is
        # by then (the synced losses print how long theirs take)
        until(f"the pieces of {name} rebuilt", lambda: not any(missing().values()), timeout=300 if synced else 150)
    except Exception:
        for bundle in sorted({p.split("/")[-1].split(".")[0] for ps in missing().values() for p in ps}):
            print(f"  not rebuilt, a piece of {bundle}")
            show(bundle)
        (faults if synced else known_no_room).append(f"{name} lost: pieces not rebuilt")
    # a few rounds more: a piece rebuilt is not rebuilt again
    for _ in range(6):
        time.sleep(5)
        rebuilds(count, names)
    did: set[str] = set()
    for lease, e in leases().items():
        if (e["gen"] or 0) > before.get(lease, 0):
            did.add("old" if by_key[e["grants"][-1]["box"]] in older else "new")
    if synced:
        laptop.succeed("commonty-storage sync", f"{theirs} /etc/older/bin/commonty-storage sync")
    named[name].succeed("systemctl start commonty-storage")
    named[name].wait_for_open_port(7480)
    if synced:
        one_copy_each(name)
    else:
        laptop.succeed("commonty-storage sync", f"{theirs} /etc/older/bin/commonty-storage sync")
    return did


def settled():
    # every box had a round lately, and none finds anything missing
    for m in named.values():
        said = m.succeed("journalctl -u commonty-storage --no-pager -o cat --since -20s | grep 'repair (disk' || true")
        if not said.strip() or re.search(r"(waiting|stuck) [1-9]", said):
            return False
    return True


# a sync while each box in turn is away leaves one copy of every piece: the
# lower box of a double has to have been the one away, so all take a turn
# before it is looked at. A box of 0.46 rebuilds what the box away held at once
def doubles_go():
    for name in named:
        turn_away(name)
    one_copy_each("every box")


def lost_in_turn(worker, kinds, which=None, synced=True):
    start, at = relayed(), time.time()
    if not synced:
        laptop.succeed("systemctl stop loadw")
    did: set[str] = set()
    for name in which or named:
        did |= lose(name, synced)
        until(f"quiet after {name}", settled)
    # which of a stripe's boxes rebuilds a piece is the rule's to pick: more
    # files until each kind here has been picked
    for _ in range(8):
        if did >= kinds:
            break
        put(4)
        did |= lose("b1", synced)
        until("quiet again", settled)
    assert did >= kinds, (worker, did)
    all_read()
    if not synced:
        doubles_go()
        write_load()
    # what each asked of the relay, for the record: a box holds itself to its
    # budget on a relay that bills (https), which this one is not, so that is
    # proved in core/storage/net/tests/net.rs
    # (a_rollout_of_old_and_new_boxes_keeps_the_relay_within_its_budget)
    minutes = (time.time() - at) / 60
    for n, b in boxes.items():
        sent = relayed()["frames"].get(b["ip"], 0) - start["frames"].get(b["ip"], 0)
        print(f"{worker} Worker, {n} ({'0.46' if n in older else 'new'}): {sent} relay frames in {minutes:.0f} minutes, {minutes:.0f} hours of a box's rounds")
    by_ip = {b["ip"]: n for n, b in boxes.items()}
    asked: dict[tuple[str, str, str, str], int] = {}
    for ask, count in relayed()["asks"].items():
        ip, op, to, status = ask.split()
        new = count - start["asks"].get(ask, 0)
        if new:
            asked[(by_ip.get(ip, "a device"), op, by_key.get(to, to[:8]), status)] = new
    for (by, op, to, status), count in sorted(asked.items(), key=lambda x: -x[1])[:16]:
        print(f"  {count} from {by}: op {op} to {to}, answered {status}")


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
place_names |= {int(v["place"]): k[5:] for k, v in rows() if k.startswith("bind:")}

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

# from here on another device of the owner reads and writes without a pause:
# a box busy with devices must never look to the others as if it lost a piece
load = device("/tmp/load", nix["recovery"])
laptop.succeed("head -c 24000000 /dev/urandom > /tmp/big", f"{load} commonty-storage put /tmp/big big", f"{load} commonty-storage sync")
files_now = " ".join(files)
for n in range(3):
    laptop.succeed(f"systemd-run --unit=load{n} --setenv={load} --setenv=PATH=$PATH sh -c 'while :; do for f in big {files_now}; do commonty-storage get $f /tmp/load{n}.out && echo done one; done; done'")


# the writer syncs, so it is off while no device is to
def write_load():
    laptop.succeed(f"systemd-run --unit=loadw --setenv={load} --setenv=PATH=$PATH sh -c 'while :; do head -c 3000000 /dev/urandom > /tmp/loadw; commonty-storage put /tmp/loadw loadw && commonty-storage sync && echo done one; sleep 20; done'")


write_load()

with subtest("the released Worker: boxes of both releases repair"):
    lost_in_turn("old", {"old", "new"})

# an owner whose devices were off all the time a box was away: the piece it
# held is there twice when it is back, and the next loss still finds room
with subtest("the released Worker: two boxes lost in turn, no device syncing meanwhile"):
    lost_in_turn("old", set(), which=["a1", "a2"], synced=False)

with subtest("this Worker, deployed first: boxes of both releases repair"):
    run_worker("new")
    lost_in_turn("new", {"old", "new"})

with subtest("this Worker: two boxes lost in turn, no device syncing meanwhile"):
    lost_in_turn("new", set(), which=["a1", "a2"], synced=False)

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

rebuilds({})
for unit in ("load0", "load1", "load2", "loadw"):
    did = int(laptop.succeed(f"journalctl -u {unit} -o cat --no-pager | grep -c 'done one' || true"))
    print(f"{unit}: {did}")
    assert did > 20, f"{unit} was to keep the boxes busy, and did {did}"
print("known fault, no room beside a spare:", known_no_room)
print("known fault, a spare on a higher box than the owner keeps:", known_doubles)
print("rebuilt after two rounds in a row without an answer:", missed_rounds)
assert not faults, "\n".join(faults)
assert known_no_room, "the known fault is gone: every piece was rebuilt with no device syncing; make it a fault again"
