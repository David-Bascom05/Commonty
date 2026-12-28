# Mixed releases (docs/design/addresses.md): two boxes of the release before
# and two of this release, first under the released storage Worker, then
# under this one with the same rows, then updated in place one at a time.
# In each state every box in turn is lost and its pieces are rebuilt by
# whichever kind of box the rule picks: under either Worker both kinds must
# have rebuilt some, and every file reads. All that time no box of this release passes the Cloudflare relay's
# budget (core/storage/net/src/relay_budget.rs, BOX).
import itertools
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
by_place = {b["place"]: n for n, b in boxes.items()}
tpm: dict[str, str] = {}
# the relay's cap for a box, a minute (relay_budget.rs, BOX)
MINUTE = 10


def within(check, timeout):
    end = time.time() + timeout
    while time.time() < end:
        if check():
            return True
        time.sleep(0.5)
    return bool(check())


def until(what, check, timeout=300):
    if within(check, timeout):
        return
    told()
    for n, m in named.items():
        print(n, m.execute("journalctl -u commonty-storage --no-pager | tail -25")[1])
    print(cloud.execute("journalctl -u storage-worker --no-pager | tail -40")[1])
    raise Exception(f"timed out: {what}")


# Box `n`'s asks of box `name` by the relay for its pieces and its room, by the
# cloud's clock: all but the reach book's, which have holds of their own and which
# the box names one by one when they are in vain
def own_asks(n, name, asks):
    its = [a for a in asks if a["by"] == boxes[n]["ip"] and a["to"] == boxes[name]["key"]]
    skew = float(cloud.succeed("date +%s.%N")) - float(named[n].succeed("date +%s.%N"))
    said = named[n].execute(f"journalctl -u commonty-storage --no-pager -o short-unix | grep 'reach book: not from {name}:' | cut -d' ' -f1")[1]
    for line in said.split():
        book = [a for a in its if a["status"] != 200 and -0.5 < float(line) + skew - a["at"] < 1]
        if book:
            its.remove(book[-1])
    return its


# How long the last of these asks in vain, one after the other, holds back the
# next at the most: twice as long each time and up to half longer, or as long as
# the Worker asked for (backoff.rs)
def hold(vain):
    return min(max(45 * 2 ** (len(vain) - 1), vain[-1]["wait"]), 1800)


# what each box holds and last said, and its asks of each other box by the
# relay: the last answer, and every ask in vain since with the time it is held
# back for after it (core/storage/net/src/backoff.rs), in seconds from now; and
# each rebuild begun and not done, with the box the piece was to go to
def told():
    for n, m in named.items():
        held = m.execute(f"cd /data/storage/o/{owner} && find pieces -type f | sort")[1].split()
        print(f"{n} ({'released' if n in older else 'new'}) holds {len(held)} pieces: {' '.join(held)}")
        print(n, "last round:", m.execute("cat /var/lib/storage-key/last-round.json")[1])
        print(n, "pieces unheard of:", m.execute("find / -xdev -name repair-quiet.json -exec cat {} +")[1])
    asks = json.loads(cloud.execute("curl -sf http://127.0.0.1:8787/test/asks")[1] or "[]")
    now = float(cloud.succeed("date +%s.%N"))
    status, out = laptop.execute(f"commonty-storage fleet status --worker {relay}")
    for lease, e in (json.loads(out)["leases"] if status == 0 else {}).items():
        if e["until"] > 0:
            to = by_place.get(e.get("claimed") or e["target"])
            print(f"rebuild of {lease} by {by_key.get(e['holder'])} to {to}: not done, its lease ends in {e['until'] - now:.0f} s")
    for n in boxes:
        for other in boxes:
            its = own_asks(n, other, asks)
            good = [a["at"] for a in its if a["status"] == 200]
            vain = [a for a in its if not good or a["at"] > good[-1]]
            if not vain:
                continue
            print(
                f"{n} asked {other} by the relay: last answer {f'{good[-1] - now:.0f} s' if good else 'never'}; in vain since "
                + ", ".join(f"{a['at'] - now:.0f} s ({a['status']}, held {hold(vain[: i + 1])} s at most)" for i, a in enumerate(vain))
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


# What each box's disk holds, listed there every second, whether its service is
# on or not: what a box may let go of is not its own list's to say but the
# stripe's (kept_whole)
SEEN = "/run/pieces-seen"
Listing = tuple[float, frozenset[str]]
listings: dict[str, list[Listing]] = {n: [] for n in named}
clock: dict[str, float] = {}


def watch():
    for n, m in named.items():
        m.succeed(
            f"echo 'while :; do echo $(date +%s.%N) $(cd /data/storage/o/{owner} && find pieces -type f) .; sleep 1; done > {SEEN} 2>/dev/null' > {SEEN}.sh",
            f"systemd-run --unit=pieces-seen --setenv=PATH=$PATH bash {SEEN}.sh",
        )
        clock[n] = time.time() - float(m.succeed("date +%s.%N"))


def look():
    for n, m in named.items():
        for line in m.succeed(f"tail -n +{len(listings[n]) + 1} {SEEN}").splitlines():
            at, *names = line.split()
            # the last line may be half written
            if names[-1:] == ["."]:
                listings[n].append((float(at) + clock[n], frozenset(names[:-1])))


def pieces_of(name):
    stripe = name.rsplit(".", 1)[0]
    k, m = stripe.rsplit(".", 1)[1].split("-")
    return [f"{stripe}.{i}" for i in range(int(k) + int(m))]


# When each piece may have been on a disk of `ls`: from the last listing without
# it to the next one without it
def spans(ls: list[Listing], name: str) -> list[tuple[float, float]]:
    out: list[tuple[float, float]] = []
    since: float | None = None
    before = ls[0][0]
    for t, held in ls:
        if name in held:
            since = before if since is None else since
        else:
            if since is not None:
                out.append((since, t))
                since = None
            before = t
    return out if since is None else [*out, (since, float("inf"))]


# The pieces of stripes once whole that were on no disk for a time, each with
# when. Boxes are not listed at one moment, and a piece that moves is put down
# before it is let go: only between two listings of each box that both lack it
# is it surely not there
def gone(seen: dict[str, list[Listing]]) -> dict[str, float]:
    end = min(ls[-1][0] for ls in seen.values())
    names = {p for ls in seen.values() for _, held in ls for p in held}
    at = {p: sorted(x for ls in seen.values() for x in spans(ls, p)) for p in names}
    out: dict[str, float] = {}
    for name in names:
        if not all(p in at for p in pieces_of(name)):
            continue
        # sure of it since each of the stripe's pieces was listed
        there = max(min(t for ls in seen.values() for t, held in ls if p in held) for p in pieces_of(name))
        for a, b in at[name]:
            if a > there:
                break
            there = max(there, b)
        if there < end:
            out[name] = there
    return out


# a box for each piece of each stripe
def apart(held: dict[str, frozenset[str]]) -> bool:
    def fits(names: list[str], used: frozenset[str]) -> bool:
        return not names or any(fits(names[1:], used | {b}) for b, on in held.items() if names[0] in on and b not in used)

    return all(fits(pieces_of(p), frozenset()) for on in held.values() for p in on)


def now_apart():
    look()
    return apart({n: ls[-1][1] for n, ls in listings.items()})


def kept_whole(when):
    look()
    lost = gone(listings)
    assert not lost, (when, {p: time.strftime("%H:%M:%S", time.gmtime(t)) for p, t in lost.items()})
    until(f"each piece on a box of its own {when}", now_apart)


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


# When a box's last repair round ended and what time it is, by its own clock
def last_round(name):
    ended, now = named[name].succeed(
        "ended=$(journalctl -u commonty-storage --no-pager -o short-unix | grep 'repair (disk 0)' | tail -1 | cut -d' ' -f1 || true); echo ${ended:-0} $(date +%s.%N)"
    ).split()
    return float(ended), float(now)


# Not tested here: a box that stops while a round of a released box runs. Such a
# round asks once which boxes are up, then goes on asking the stopped one: 4 to
# 6 times a stripe at 23 s each (two dials of 10 s, 3 s for the direct address),
# and may send the rebuilds to it. With this test's stripes that is up to half
# an hour, and it is the released code: a box of this release gives such a box
# up for the round (core/storage/store/src/round.rs, with its own tests). So a
# box is stopped while every released box left is between two rounds: it sleeps 5 s
# after the line that ends one (storage.nix, repairEvery). The boxes of this
# release are not waited for: a stop may fall into their rounds
def stop_between_rounds(name):
    left = [n for n in named if n != name and n in older]

    def between():
        return all(now - ended < 3.5 for ended, now in map(last_round, left))

    end = time.time() + 300
    # all at one moment, and still so right before the stop
    while not (between() and between()):
        if time.time() > end:
            told()
            raise Exception(f"{name} was never stopped, no rebuild failed: for 300 s the released boxes left ({', '.join(left)}) were not between two rounds at one moment")
        time.sleep(0.5)
    named[name].succeed("systemctl stop commonty-storage")


# By each released box's own clock, when a box last came back. The next round there
# can wait half a minute on the connection it had to that box before, and the
# next stop must not meet it: `settled` only once a round ended after this
since: dict[str, float] = {}
started: dict[str, float] = {}


def came_back(name):
    started[name] = time.time()
    named[name].wait_for_open_port(7480)
    for n in older:
        since[n] = float(named[n].succeed("date +%s.%N"))


# the test's own stops and starts are no failures: a box's five starts an
# hour (memory.nix) are for those
# systemd lets go of a stopped unit that did not fail: nothing to reset then
def start_again(name):
    named[name].succeed(
        "systemctl reset-failed commonty-storage || ! systemctl is-failed --quiet commonty-storage",
        "systemctl start commonty-storage",
    )
    came_back(name)


# For 20 minutes after a box of this release took a rebuilt piece it takes no
# other piece of that stripe from another box (core/storage/net/src/server.rs,
# UNHEARD_FOR). Silence is counted 60 times faster here (storage.nix, timeScale)
# and those minutes are not, so the next loss falls into them, and a box of 0.47
# that is refused claims the rebuild again each round and keeps the others from
# it until they are over. By box and stripe, when they are: what came to a box
# and was on another before, since the box last started, which ends them too
UNHEARD_FOR = 1200


def refusals():
    look()
    out: dict[tuple[str, str], float] = {}
    for n in named:
        if n in older:
            continue
        for (_, had), (t, has) in itertools.pairwise(listings[n]):
            if t <= max(time.time() - UNHEARD_FOR, started.get(n, 0.0)):
                continue
            for p in has - had:
                if any(p in held for o in named if o != n for at, held in listings[o] if at <= t):
                    out[n, p.rsplit(".", 1)[0]] = t + UNHEARD_FOR
    return out


# Waited for before each loss, those minutes would be hours in all: a box that
# has some left starts again. But a start clears more than them, the asks it
# holds back for one, and could hide a fault there: so only such a box does (none
# before the first loss of all, when nothing has moved), and one loss with boxes
# of 0.47 is left to wait them out (lost_in_turn)
def refusals_over(name):
    for n in sorted({n for n, _ in refusals()} - {name}):
        stop_between_rounds(n)
        start_again(n)
        until(f"quiet after {n} started again", settled)


# The box that rebuilds a piece of a lost one, by the rule (turn_of), of the
# boxes left that hold a piece of its stripe
def turn(piece, rest):
    stripe, i = piece.rsplit(".", 1)
    left = sorted((n for n in rest if any(p.startswith(f"{stripe}.") for p in pieces(n))), key=lambda n: int(boxes[n]["place"]))
    return left[int(i) % len(left)]


# Whether the released box `n` counts the lost `name` as gone, by its own status:
# it asked it for its room in vain a second time, 600 s into the silence it counts
def found_gone(n):
    return json.loads(named[n].succeed("cat /var/lib/storage-key/last-round.json"))["behind"] > 0


# For how many seconds more at the most box `n` may be holding back that ask:
# until its last hold ends, and two rounds to send the next
def holds_back(n, name, began):
    now = float(cloud.succeed("date +%s.%N"))
    asks = json.loads(cloud.succeed("curl -sf http://127.0.0.1:8787/test/asks"))
    vain = [a for a in own_asks(n, name, asks) if a["status"] != 200 and a["at"] > now - (time.time() - began)]
    return vain[-1]["at"] + hold(vain) + TWO_ROUNDS - now if vain else 0.0


TWO_ROUNDS = 120


# `name` is lost for 800 s and not all of `due`, pieces it held, are back.
# Nothing may be lost for it: each is still on its disk, the stripe's others are
# on two other boxes, and every file reads without it. More time is given for
# one cause alone: a released box whose turn it is holds back the ask that would
# tell it that `name` is gone. It counts silence 60 times faster here, but its
# holds run in real seconds, and an ask for a piece can take the moment the one
# for room waited for (the room's alone counts as silence): then that waits out
# one hold more. Once it knows, it has two rounds
def overdue(name, due, rest, began):
    def back():
        return due <= set().union(*(pieces(n) for n in rest))

    on = {n: pieces(n) for n in rest}
    missing = due - set().union(*on.values())
    assert missing <= pieces(name), (name, "let go of", missing - pieces(name))
    for p in missing:
        others = [{n for n in rest if q in on[n]} for q in pieces_of(p) if q != p]
        assert all(others) and len(set().union(*others)) >= 2, (p, others)
    all_read()
    turns = {turn(p, rest) for p in missing}
    if not turns <= older or any(found_gone(n) for n in turns):
        until(f"the pieces of {name} rebuilt", back, timeout=0)
    for n in sorted(turns):
        while not found_gone(n) and not back():
            left = holds_back(n, name, began)
            if left <= 0 or time.time() > began + 3600:
                told()
                raise Exception(f"{n} never asked {name} a second time in vain: {time.time() - began:.0f} s after {name} was lost it does not count it as gone")
            print(f"{name} lost for {time.time() - began:.0f} s, {len(missing)} pieces not rebuilt: {n} (released) holds back its ask for {left - TWO_ROUNDS:.0f} s more at most")
            within(lambda n=n: found_gone(n), 30)
    until(f"the pieces of {name} rebuilt within two rounds after {', '.join(sorted(turns))} found it gone", back, timeout=TWO_ROUNDS)
    print(f"{name} lost: all back after {time.time() - began:.0f} s")


# one box lost: every piece it held is on another within the deadline, and
# the leases that say who did it, each as its kind of box names a piece
def lose(name, worker, again=True):
    if again:
        refusals_over(name)
    before = {k: len(v["grants"]) for k, v in leases().items()}
    lost = pieces(name)
    stop_between_rounds(name)
    rest = [n for n in named if n != name]
    began = time.time()
    # the pieces a box still refuses, until when
    held: dict[str, float] = {}
    for (n, stripe), t in refusals().items():
        for p in lost if n != name else ():
            if p.startswith(f"{stripe}."):
                held[p] = max(t, held.get(p, 0.0))

    def back(which):
        return lambda: which <= set().union(*(pieces(n) for n in rest))

    # A box the relay alone reaches is asked again 3 hours after its last answer,
    # 180 s here (resource.rs, ROOM_EVERY); that ask in vain is the silence a
    # rebuild waits for. But an ask in vain holds back the next one, in real
    # seconds (backoff.rs), and other asks can come first. So at the longest:
    #   315 s  three holds before that ask: 45 + 90 + 180
    #   360 s  the hold after it, before the ask that finds the box silent
    #   120 s  two rounds, up to 60 s each with direct routes that time out
    # is 795 s; more only for the cause overdue names
    due = lost - set(held)
    if not within(back(due), 800):
        overdue(name, due, rest, began)
    # or, where a box refuses one, two rounds after it no longer does
    if held:
        end = max(held.values())
        until(f"the pieces of {name} a box refused rebuilt", back(set(held)), timeout=max(began + 800, end + 120) - time.time())
        print(f"{name} lost: {len(held)} of its {len(lost)} pieces a box may have refused, for {end - began:.0f} s: all back after {time.time() - began:.0f} s")
    did: set[str] = set()
    for lease, e in leases().items():
        if len(e["grants"]) > before.get(lease, 0):
            by, to = by_key[e["grants"][-1]["box"]], by_place.get(e["grants"][-1]["place"])
            print(f"{name} lost: {lease} rebuilt by {by} ({'released' if by in older else 'new'}) on {to}")
            did.add("old" if by in older else "new")
    start_again(name)
    laptop.succeed("commonty-storage sync")
    return did


def settled():
    # every box had a round lately, and none finds anything missing
    if any(last_round(n)[0] <= since.get(n, 0.0) for n in older):
        return False
    for m in named.values():
        said = m.succeed("journalctl -u commonty-storage --no-pager -o cat --since -20s | grep 'repair (disk' || true")
        if not said.strip() or re.search(r"(waiting|stuck) [1-9]", said):
            return False
    return True


# A box whose loss gives a box of `kind` a rebuild for certain, by the rule
# that picks who does it (commonty-storage-core, repairer): of the two left of a
# stripe, sorted by place, the one at the lost piece's number modulo 2. Only of
# a stripe with each piece once, on three boxes: the fourth is then free for it,
# also to a release that counts an extra copy as a holder
def turn_of(kind):
    stripes: dict[str, list[tuple[int, str]]] = {}
    for n in named:
        for p in pieces(n):
            stripe, i = p.rsplit(".", 1)
            stripes.setdefault(stripe, []).append((int(i), n))
    for _, on in sorted(stripes.items()):
        if sorted(i for i, _ in on) != [0, 1, 2] or len({n for _, n in on}) != 3:
            continue
        for i, lost in sorted(on):
            left = sorted((n for _, n in on if n != lost), key=lambda n: int(boxes[n]["place"]))
            if ("old" if left[i % 2] in older else "new") == kind:
                return lost
    return None


def lost_in_turn(worker, kinds, which=None, waits=None):
    start, at = relayed(), time.time()
    did: set[str] = set()
    for name in which or named:
        did |= lose(name, worker, again=name != waits)
        until(f"quiet after {name}", settled)
    # which of a stripe's boxes rebuilds a piece is the rule's to pick: for a
    # kind not picked yet, the box whose loss makes it the pick is stopped, and
    # files are added while no stripe has such a box
    for _ in range(8):
        if did >= kinds:
            break
        kind = min(kinds - did)
        lost = turn_of(kind)
        if lost is None:
            put(4)
            continue
        did |= lose(lost, worker)
        assert kind in did, (worker, kind, lost, did)
        until("quiet again", settled)
    assert did >= kinds, (worker, did)
    kept_whole(f"under the {worker} Worker")
    all_read()
    minutes = (time.time() - at) / 60 + 1
    for n, b in boxes.items():
        sent = relayed().get(b["ip"], 0) - start.get(b["ip"], 0)
        print(f"{worker} Worker, {n} ({'released' if n in older else 'new'}): {sent} relay frames in {minutes:.0f} minutes")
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
watch()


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
    # a1's pieces have just moved when a2 is lost: that loss waits
    lost_in_turn("old", {"old", "new"}, waits="a2")

with subtest("this Worker, deployed first: boxes of both releases repair"):
    run_worker("new")
    lost_in_turn("new", {"old", "new"})

for name in ("b2", "a1"):
    with subtest(f"{name} takes this release in place: nothing it held is lost"):
        kept_whole(f"before {name} is updated")
        out = named[name].execute("/etc/next/bin/switch-to-configuration test 2>&1")[1]
        named[name].succeed("systemctl start commonty-storage")
        came_back(name)
        assert "commonty-retention" in named[name].succeed("systemctl list-units --no-legend 'commonty-*'"), out
        older.discard(name)
        until("quiet after the update", settled)
        # a copy that went from this box has its piece on another
        kept_whole(f"after {name} is updated")
        lost_in_turn("new", {"new"} | ({"old"} if older else set()), which=["b1", name])
