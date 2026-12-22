# A copy repair lets go while a recovery commit pins it stays on its box
# (retained), and goes once that commit is superseded and 90 days of signed
# time have passed: the test's time authorities on the box answer 92 days on.
# Nothing else is deleted: the files still read.
import json
import re
import time
from typing import Any, cast

named = {"a1": a1, "a2": a2, "b1": b1, "b2": b2}
boxes = cast(dict[str, dict[str, Any]], nix["boxes"])
relay = str(nix["relay"])
owner = str(nix["owner"])
pinned = {1: "NA-US-northeast", 2: "EU-DE", 3: "AS-JP"}
tpm: dict[str, str] = {}


def spec(name):
    b = boxes[name]
    direct = f"direct=http://{b['ip']}:7480&" if b["home"] == 1 else ""
    vouch = tpm[name].replace("+", "-").replace("/", "_").rstrip("=")
    return f"'net:{b['key']}?{direct}relay={relay}&tpm={vouch}'"


def held(name):
    out = named[name].succeed(f"cd /data/storage/o/{owner} 2>/dev/null && find pieces -type f || true")
    return set(out.split())


def until(what, check, timeout=240):
    end = time.time() + timeout
    while time.time() < end:
        if check():
            return
        time.sleep(3)
    raise Exception(f"timed out: {what}")


# (bundle, piece, place) as the newest stripe records list them, of any box
def listed_places():
    newest: dict[str, Any] = {}
    for m in named.values():
        if m.execute("systemctl is-active commonty-storage")[0] != 0:
            continue
        out = m.succeed(
            "python3 - <<'EOF'\n"
            "import glob, json, struct\n"
            "out = {}\n"
            f"for p in glob.glob('/data/storage/o/{owner}/stripes/*'):\n"
            "    b = open(p, 'rb').read()\n"
            "    if b[:18] != b'commonty stripe v2': continue\n"
            "    at = 18 + 32 + 8 + 16\n"
            "    for _ in range(2):\n"
            "        n, = struct.unpack_from('<Q', b, at); at += 8 + 32 * n\n"
            "    at += 32 + 64; rev, n = struct.unpack_from('<QQ', b, at); at += 16\n"
            "    out[b[18:50].hex()] = [rev, [list(struct.unpack_from('<QQ', b, at + 24 * i)) for i in range(n)]]\n"
            "print(json.dumps(out))\n"
            "EOF"
        )
        for bundle, (rev, holders) in json.loads(out).items():
            if bundle not in newest or newest[bundle][0] < rev:
                newest[bundle] = (rev, holders)
    return {(bundle, piece, str(place)) for bundle, (_, holders) in newest.items() for piece, place in holders}


def repair_said(name):
    return named[name].succeed("journalctl -u commonty-storage --no-pager | grep 'repair (' || true")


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
cloud.wait_until_succeeds("test $(journalctl -u storage-worker | grep -c 'connected ') -ge 4", timeout=120)

with subtest("protected over three homes, the first home's pieces all on a1"):
    laptop.succeed(f"echo {nix['recovery']} | commonty-storage init --recover -")
    laptop.succeed(f"commonty-storage worker {nix['workerKey']}")
    for name, b in boxes.items():
        laptop.succeed(f"commonty-storage boxes add {spec(name)} --region {b['region']} --home {b['homeName']} --name {name}")
    laptop.succeed("commonty-storage sync")
    for name, b in boxes.items():
        laptop.succeed(f"commonty-storage protect-home {name} {pinned[b['home']]} house{b['home']}")
    # a2 away while the file goes up: the first home's pieces land on a1
    a2.succeed("systemctl stop commonty-storage")
    laptop.succeed("head -c 3000000 /dev/urandom > /tmp/movie")
    laptop.succeed("commonty-storage put /tmp/movie movie", "commonty-storage sync")
    laptop.wait_until_succeeds(
        "commonty-storage protect 2>&1 | tee /dev/stderr | grep -q '\"current_protected\":true'", timeout=180
    )
    a2.succeed("systemctl start commonty-storage")
    a2.wait_for_open_port(7480)
    moved = held("a1")
    assert moved and not held("a2"), (moved, held("a2"))

with subtest("a1 away: its pieces are rebuilt on a2, and a commit pins them there"):
    a1.succeed("systemctl stop commonty-storage")
    on_a2 = {(p.split("/")[-1].split(".")[0], int(p.rsplit(".", 1)[1]), str(boxes["a2"]["place"])) for p in moved}
    # held, and in the records the device reads, so its commit pins them
    until(
        "a2 holds the first home's pieces, and the records say so",
        lambda: moved <= held("a2") and on_a2 <= listed_places(),
    )
    # The device learns them, and signs that both copies are kept; then a
    # protected commit, admitted on a2 too, pins a2's rebuilt copies. Boxes
    # admit a commit as they can (each try syncs again)
    def pinned_on_a2():
        laptop.succeed("commonty-storage sync")
        if '"current_protected":true' not in laptop.execute("commonty-storage protect 2>&1")[1]:
            return False
        current = laptop.succeed("cat /root/.local/share/commonty-storage/recovery-current").strip().split("/")[-1]
        return a2.execute(f"test -e /data/storage/o/{owner}/recovery/commits/{current}")[0] == 0

    try:
        until("a protected commit admitted on a2", pinned_on_a2, timeout=240)
    except Exception:
        print(laptop.execute("commonty-storage protect 2>&1; cat /root/.local/share/commonty-storage/recovery-current")[1])
        print(a2.execute(f"ls /data/storage/o/{owner}/recovery/commits; journalctl -u commonty-retention -u commonty-storage --no-pager | tail -15")[1])
        raise

with subtest("a1 back: a2 lets its copies go, and keeps them while the commit pins them"):
    a1.succeed("systemctl start commonty-storage")
    a1.wait_for_open_port(7480)

    def let_go():
        laptop.succeed("commonty-storage sync")
        return re.search(r"(removed|retained) [1-9]", repair_said("a2")) is not None

    until("a2 lets its copies go", let_go)
    said = repair_said("a2")
    assert re.search(r"retained [1-9]", said), said
    # retained: the bytes are still on a2, outside the records
    assert moved <= held("a2"), (moved, held("a2"))
    # settled: a sync places nothing again and writes no piece
    laptop.succeed("commonty-storage sync")
    out = laptop.succeed("commonty-storage sync 2>&1")
    assert "placing" not in out and "moving" not in out, out
    laptop.succeed("commonty-storage get movie /tmp/out-movie", "cmp /tmp/movie /tmp/out-movie")

with subtest("92 days of signed time on: the commit's pin expires, and the retained copies are gone"):
    # a newer commit supersedes the one that pinned them: a sync with
    # nothing new commits nothing, so something new goes up
    laptop.succeed("echo later > /tmp/later", "commonty-storage put /tmp/later later", "commonty-storage sync")

    # the retirements the authority's cleanup still has to finish, and how
    # many of them have no signed start yet
    def unanchored():
        return a2.succeed(
            "python3 - <<'EOF'\n"
            "import glob, json\n"
            "r = '/data/storage/.retained-v1'\n"
            "tasks = [json.load(open(t)) for t in glob.glob(r + '/lifecycle/*')]\n"
            "print(sum(json.load(open(f\"{r}/retirements/{t['retirement']}/state\"))['start'] is None for t in tasks), len(tasks))\n"
            "EOF"
        ).split()

    # every retirement has its signed start before time moves
    try:
        until("every retirement on a2 anchored", lambda: unanchored()[0] == "0", timeout=180)
    except Exception:
        print(unanchored(), a2.execute("journalctl -u commonty-retention --no-pager | tail -30")[1])
        raise
    a2.succeed("echo $((92 * 86400)) > /run/roughtime-offset")

    def gone():
        if not (moved & held("a2")):
            return True
        # the authority's retries wait a day of the box's own clock: move it on
        a2.succeed("date -s @$(( $(date +%s) + 2 * 86400 ))")
        return False

    try:
        until("the retained copies are reclaimed", gone, timeout=300)
    except Exception:
        print(a2.execute(
            "cat /data/storage/.retained-v1/lifecycle-status; echo; "
            "for t in /data/storage/.retained-v1/lifecycle/*; do cat $t; echo; done; "
            "ls -la /data/storage/.retained-v1/pins /data/storage/.retained-v1/retired-commits 2>&1; "
            "for f in /data/storage/.retained-v1/pins/*; do head -c 2000 $f; echo; done; "
            f"ls /data/storage/o/{owner}/recovery/commits /data/storage/o/{owner}/recovery/certificates 2>&1; "
            "journalctl -u commonty-retention --no-pager | grep -v 'pin ledger generation' | tail -20"
        )[1])
        print("left on a2:", sorted(moved & held("a2")), "listed:", sorted(listed_places()))
        print(repair_said("a2"), laptop.execute("commonty-storage status 2>&1")[1])
        for n in named:
            print(n, named[n].execute("journalctl -u commonty-storage -u commonty-retention --no-pager | grep -i 'written again\\|rebuilt [1-9]\\|put ' | tail -10")[1])
        raise
    # what a1 and the other homes hold is untouched, and the file reads
    assert moved <= held("a1"), (moved, held("a1"))
    laptop.succeed("commonty-storage get movie /tmp/out-movie2", "cmp /tmp/movie /tmp/out-movie2")
