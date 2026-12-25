# Four boxes in two homes and a laptop, in three parts on the same machines
# (storage-boxes.nix), each after files put at 2+1 and read back:
# homes: the homes the owner pinned, and where the Worker saw each box connect
# from (each box claims a made-up place);
# losses: a box lost and repaired around, one copy of each rebuilt piece removed
# when it returns and the laptop has checked them; a box with damaged or missing
# data caught by the checks, losing nothing; "this box is mine": each member sees
# only their own boxes, renames one, and removes one, whose pieces of theirs move
# to the other boxes; a box whose storage is killed again and again, as for
# memory: left down, the files read from the others, and it comes back whole;
# removal: an admin removes the second member: refused at once, retained despite
# the grace; then the recovery key replaced.
import functools
import json
import re
import time
from typing import Any, cast

# `machines` is the driver's own list: these are the boxes by name
named = {"a1": a1, "a2": a2, "b1": b1, "b2": b2}
boxes = cast(dict[str, dict[str, Any]], nix["boxes"])
relay = str(nix["relay"])


tpm: dict[str, str] = {}


def spec(name, tpm_of=None):
    b = boxes[name]
    direct = f"direct=http://{b['ip']}:7480&" if b["home"] == 1 else ""
    vouch = tpm[tpm_of or name].replace("+", "-").replace("/", "_").rstrip("=")
    return f"'net:{b['key']}?{direct}relay={relay}&tpm={vouch}'"


def device(d):
    env = f"COMMONTY_STORAGE_DIR={d}"
    laptop.succeed(f"echo {nix['recovery']} | {env} commonty-storage init --recover -")
    # the Worker's key, as fleet.json's storageWorkerKey gives it
    laptop.succeed(f"{env} commonty-storage worker {nix['workerKey']}")
    for name, b in boxes.items():
        laptop.succeed(
            f"{env} commonty-storage boxes add {spec(name)} "
            f"--region {b['region']} --home {b['homeName']} --name {name}"
        )
    known_and_pinned(env)
    return env


# As `init --recover` says: add the boxes, then sync. The sync puts the device
# in the account and gives that to the Worker, which says where boxes are only
# to keys it knows. The owner pins each box's home.
def known_and_pinned(env):
    laptop.succeed(f"{env} commonty-storage sync")
    for name, b in boxes.items():
        laptop.succeed(f"{env} commonty-storage protect-home {name} {pinned[b['home']]} house{b['home']}")


pinned = {1: "NA-US-northeast", 2: "EU-DE"}


readers = 0
prepared = 0


# devices with nothing cached, set up while every box answers (a box is added
# only when it proves who it is): every byte they read comes from the boxes
def prepare_readers(n):
    global prepared
    for _ in range(n):
        prepared += 1
        device(f"/tmp/reader{prepared}")


def fresh_read():
    global readers
    readers += 1
    env = f"COMMONTY_STORAGE_DIR=/tmp/reader{readers}"
    laptop.succeed(f"{env} commonty-storage sync")
    for f in files:
        laptop.succeed(f"{env} commonty-storage get {f} /tmp/out-{f}")
        laptop.succeed(f"cmp /tmp/{f} /tmp/out-{f}")


# the newest stripe record of each bundle any box holds: (pieces, [(piece, place)])
def records():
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
            "    at = 18 + 32; k, m = struct.unpack_from('<II', b, at); at += 8 + 16\n"
            "    for _ in range(2):\n"
            "        n, = struct.unpack_from('<Q', b, at); at += 8 + 32 * n\n"
            "    at += 32 + 64; rev, n = struct.unpack_from('<QQ', b, at); at += 16\n"
            "    hs = [struct.unpack_from('<QQ', b, at + 24 * i) for i in range(n)]\n"
            "    out[b[18:50].hex()] = [k + m, rev, hs]\n"
            "print(json.dumps(out))\n"
            "EOF"
        )
        for bundle, (n, rev, hs) in json.loads(out).items():
            if bundle not in newest or newest[bundle][1] < rev:
                newest[bundle] = (n, rev, [tuple(h) for h in hs])
    return {b: (n, hs) for b, (n, _, hs) in newest.items()}


def pieces(name):
    m = named[name]
    if m.execute("systemctl is-active commonty-storage")[0] != 0:
        return set()
    out = m.succeed(f"cd /data/storage/o/{owner} && find pieces -type f 2>/dev/null || true")
    return set(out.split())


def fleet(what, extra=""):
    return json.loads(laptop.succeed(f"commonty-storage fleet {what} --worker {relay} {extra}"))


def until(what, check, timeout=240):
    end = time.time() + timeout
    while time.time() < end:
        if check():
            return
        time.sleep(3)
    raise Exception(f"timed out: {what}")


start_all()
# each box has its TPM key, as enrolment leaves it, and its data pool
for name, m in named.items():
    m.wait_for_unit("test-tpm-key.service")
    m.wait_for_unit("test-pool.service")
    m.succeed("zfs get -H -o value encryption,mounted data/enc/data | grep -c 'aes-256-gcm\\|yes' | grep -q 2")
    tpm[name] = m.succeed("cat /var/lib/commonty/box-key.spki").strip()
owner = str(nix["owner"])
# a second owner, served by the same boxes as the first: both are members of
# the users log, the first its admin, and nothing else names either
laptop.succeed(f"echo {nix['other_recovery']} | COMMONTY_STORAGE_DIR=/tmp/other commonty-storage init --recover - --name other")
other = laptop.succeed("commonty-storage fleet owner --dir /tmp/other").strip()
assert other == nix["other_owner"] and other != owner, other

# the admin gives the Worker the boxes' TPM keys (fleet/boxes/<name>.key); the
# members it serves it reads from the users service's signed roots table
worker_boxes = json.dumps({n: {"tpm": t} for n, t in tpm.items()})
cloud.succeed(
    f"echo BOXES='{worker_boxes}' > /run/storage-worker.env",
    "systemctl start storage-worker",
)
cloud.wait_for_open_port(8787)

with subtest("no box is told whom it serves: no owner's key in anything built or given"):
    for m in named.values():
        for k in (owner, other):
            m.fail(f"grep -rqF {k} /etc/commonty-storage /etc/systemd/system/commonty-storage.service")
        m.fail("test -e /run/secrets/storage-owner")
for m in named.values():
    m.succeed("systemctl start commonty-storage")
    m.wait_for_open_port(7480)
    if m.execute("test -s /var/lib/storage-key/box.key.tpm")[0] != 0:
        print(m.execute("journalctl -u commonty-storage --no-pager | tail -40")[1])
        raise Exception("the box's key has no TPM signature")
    # a TPM's signature comes as r and s, or in DER: both are taken
    print(m.succeed("cut -d' ' -f2 /var/lib/storage-key/box.key.tpm | tr -- '-_' '+/' | base64 -d 2>/dev/null | od -An -tx1 | head -2"))
cloud.wait_until_succeeds("test $(journalctl -u storage-worker | grep -c 'connected ') -ge 4", timeout=120)

with subtest("a box is taken only with its network key signed by its own TPM key"):
    probe = "COMMONTY_STORAGE_DIR=/tmp/probe"
    laptop.succeed(f"echo {nix['recovery']} | {probe} commonty-storage init --recover - --name probe")
    unvouched = f"'net:{boxes['a1']['key']}?direct=http://{boxes['a1']['ip']}:7480'"
    laptop.fail(f"{probe} commonty-storage boxes add {unvouched} --region r --home h --name a1")
    laptop.fail(f"{probe} commonty-storage boxes add {spec('a1', tpm_of='a2')} --region r --home h --name a1")
    laptop.fail(f"{probe} commonty-storage boxes add {spec('b1', tpm_of='a1')} --region r --home h --name b1")
    laptop.succeed(f"{probe} commonty-storage boxes add {spec('b1')} --region r --home h --name b1")

with subtest("files go from the laptop to the boxes at 2+1, and read back"):
    files = ["movie", "photo", "note"]
    laptop.succeed(
        "head -c 20000000 /dev/urandom > /tmp/movie",
        "head -c 3000000 /dev/urandom > /tmp/photo",
        "echo 'a note' > /tmp/note",
    )
    device("/root/.local/share/commonty-storage")
    prepare_readers(1)
    for f in files:
        laptop.succeed(f"commonty-storage put /tmp/{f} {f}")
    laptop.succeed("commonty-storage sync")
    # two homes are not enough for home-loss protection: best effort, and said so
    assert "BEST EFFORT" in laptop.succeed("commonty-storage status")
    held = {n: pieces(n) for n in named}
    total = sum(len(p) for p in held.values())
    assert total >= 6 and total % 3 == 0, held
    # every box holds a piece of some stripe: the spread used both homes
    assert sum(1 for p in held.values() if p) >= 3, held
    fresh_read()


def space(name, who):
    return named[name].succeed(
        f"cd /data/storage/o/{who} 2>/dev/null && find pieces stripes -type f -exec sha256sum {{}} + | sort || true"
    )


# once, when the parts run one after another
@functools.cache
def second_owner():
    with subtest("a second owner's files live apart on the same boxes"):
        prepare_readers(1)
        first = {n: space(n, owner) for n in named}
        env = "COMMONTY_STORAGE_DIR=/tmp/other"
        for name, b in boxes.items():
            laptop.succeed(
                f"{env} commonty-storage boxes add {spec(name)} "
                f"--region {b['region']} --home {b['homeName']} --name {name}"
            )
        known_and_pinned(env)
        laptop.succeed("head -c 2000000 /dev/urandom > /tmp/theirs")
        laptop.succeed(f"{env} commonty-storage put /tmp/theirs theirs", f"{env} commonty-storage sync")
        laptop.succeed(f"{env} commonty-storage get theirs /tmp/out-theirs", "cmp /tmp/theirs /tmp/out-theirs")
        assert sum(1 for n in named if space(n, other).strip()) >= 3
        # the first owner's pieces and records are as they were, and it reads only its own
        for n in named:
            assert space(n, owner) == first[n], n
        laptop.fail("commonty-storage get theirs /tmp/nope")
        fresh_read()


def homes():
    with subtest("regions are the Worker's, homes are what the boxes saw of each other"):
        key_of = {n: boxes[n]["key"] for n in named}
        out = fleet("where")
        at = {s["box"]: s for s in out["statements"]}
        assert all(key_of[n] in at for n in named), out
        assert at[key_of["a1"]]["region"] == at[key_of["a2"]]["region"] == "NA-US-northeast", out
        assert at[key_of["b1"]]["region"] == at[key_of["b2"]]["region"] == "EU-DE", out
        # the Worker names no home, and holds no name for one
        assert all(s["home"] == "unknown" for s in out["statements"]), out
        assert out["named"] == [], out
        said = json.dumps(out)
        assert "198.51.100" not in said and "203.0.113" not in said and "York" not in said, said
        # the boxes of each home saw each other on their house network, but the
        # homes meet here only through the relay, so no box of the other home
        # ever saw them directly: a group is a home of its own only once a box
        # outside it saw it (colluding boxes cannot pass for two homes), so all
        # four are in the shared unknown home, as the laptop reads them from the
        # boxes' book. Two NAT homes that do see each other come out as two
        # homes in tests/transport/copies.py.
        def homes_listed():
            listing = laptop.succeed("commonty-storage boxes")
            ids = {}
            for n in named:
                line = next(l for l in listing.splitlines() if key_of[n][:16] in l or n in l)
                ids[n] = next(w for w in line.split() if w.startswith(("obs:", "owner:", "unknown")))
            return listing, ids
        def one_unknown_home():
            listing, ids = homes_listed()
            # the boxes did see each other in their houses: statements are there
            return all(ids[n].startswith("unknown") for n in named)
        until("the shared unknown home", one_unknown_home, 300)
        # and what the boxes saw in their houses is in their book: statements
        # signed by the observer, with no address in them
        def statements():
            book = json.loads(named["a1"].succeed("cat /var/lib/storage-key/reach-book"))
            return book.get("homes", [])
        until("the boxes' statements of each other", lambda: len(statements()) > 0, 300)
        said = json.dumps(statements())
        assert all(ip not in said for ip in ("10.1.0.", "10.2.0.")), said
        listing, ids = homes_listed()
        # every box said it was in "claimed": the laptop shows what was signed
        assert "claimed" not in listing and "NA-US-northeast" in listing and "EU-DE" in listing, listing
        # and the files went to both regions, every stripe of them
        stripes: dict[str, set[int]] = {}
        for n in named:
            for p in held[n]:
                stripes.setdefault(p.rsplit(".", 1)[0], set()).add(boxes[n]["home"])
        assert stripes and all(h == {1, 2} for h in stripes.values()), stripes
        # a name for a home counts only from a device of the box's own owner:
        # these boxes have none (they serve the users log's members), so every
        # box refuses a member's name and the homes stay as the boxes saw them
        # (an owner's name taken and handed back: core/storage/net/tests/net.rs)
        out = laptop.fail(f"commonty-storage fleet home --worker {relay} --box {key_of['b2']} --home garage 2>&1")
        assert "no box took the name" in out, out
        listing, ids = homes_listed()
        assert all(ids[n].startswith("unknown") for n in named) and "garage" not in listing, listing


def losses():
    second_owner()
    prepare_readers(5)

    with subtest("a box goes away: files still read, and its pieces are rebuilt once"):
        victim = max(["b1", "b2"], key=lambda n: len(held[n]))
        lost = held[victim]
        assert lost, held
        named[victim].succeed("systemctl stop commonty-storage")
        fresh_read()
        rest = [n for n in named if n != victim]

        def rebuilt():
            now_held = set().union(*(pieces(n) for n in rest))
            return lost <= now_held

        until("repair onto the remaining boxes", rebuilt)
        fresh_read()
        status = fleet("status")
        leases = status["leases"]
        assert len(leases) == len(lost), (leases, lost)
        for name, lease in leases.items():
            assert len(lease["grants"]) == 1, (name, lease)
            assert lease["gen"] == 1, (name, lease)

    with subtest("it comes back: one copy of each stays in the records once the laptop has checked both"):
        # the laptop checks the rebuilt copies while the box is away, and signs
        # where each piece is kept; only that lets a box drop a copy. Its commit
        # here also pins the rebuilt copies where it is admitted: a dropped copy
        # a commitment pins stays retained until the pin expires, outside the records
        laptop.succeed("commonty-storage sync")
        named[victim].succeed("systemctl start commonty-storage")
        named[victim].wait_for_open_port(7480)

        def one_holder_each():
            laptop.succeed("commonty-storage sync")
            newest = records()
            return bool(newest) and all(
                sorted(h[0] for h in holders) == list(range(n)) for n, holders in newest.values()
            )

        try:
            until("one holder of each piece in the stripe records", one_holder_each)
        except Exception:
            # which copies stayed, and what each box's rounds said
            for n in named:
                print(n, sorted(pieces(n)))
                print(named[n].execute("journalctl -u commonty-storage --no-pager | grep -v 'removed 0, retained 0, bad 0' | tail -15")[1])
            print(records())
            print(laptop.execute("commonty-storage status 2>&1")[1])
            raise
        # every lost piece is held, and the extra copies were let go visibly:
        # removed, or retained where a commitment admitted on that box still
        # pins it (which boxes a commit is admitted on varies, so either may show)
        for p in lost:
            assert any(p in pieces(n) for n in named), p
        said = "".join(named[n].succeed("journalctl -u commonty-storage --no-pager") for n in named)
        assert re.search(r"(removed|retained) [1-9]", said), "no box reported letting a copy go"
        # settled: a sync places nothing again and writes no piece
        laptop.succeed("commonty-storage sync")
        out = laptop.succeed("commonty-storage sync 2>&1")
        assert "placing" not in out and "moving" not in out, out
        fresh_read()

    with subtest("a box with changed and missing data fails its checks and loses nothing"):
        liar = max(rest, key=lambda n: len(pieces(n)))
        m = named[liar]
        since = {n: named[n].succeed("date +%s").strip() for n in named}
        # half its pieces get changed bytes, the other half keep only the header
        m.succeed(
            "systemctl stop commonty-storage",
            """python3 - <<'EOF'
import os, struct
names = sorted(os.path.join(d, f) for d, _, fs in os.walk('/data/storage/o/OWNER/pieces') for f in fs)
for i, p in enumerate(names):
    b = bytearray(open(p, 'rb').read())
    n = struct.unpack_from('<Q', b, 52)[0]
    head = 64 + 32 * ((n + 65535) // 65536)
    if i % 2 == 0:
        for j in range(head, len(b), 997):
            b[j] ^= 0xFF
    else:
        b = b[:head]
    open(p, 'wb').write(bytes(b))
EOF""".replace("OWNER", owner),
        )
        tampered = set(m.succeed(f"cd /data/storage/o/{owner} && find pieces -type f -exec sha256sum {{}} + | cut -d' ' -f1").split())
        # it serves as before, but never repairs or cleans: it only lies
        m.succeed(
            "python3 -c \"import json; c = json.load(open('/etc/commonty-storage/box.json')); "
            "c['repair_every'] = 1000000; json.dump(c, open('/tmp/liar.json', 'w'))\"",
            # as the service's own user: a file it writes as root (the account a new
            # device puts meanwhile) the real server could no longer read
            "systemd-run --unit liar --uid commonty-storage --gid commonty-storage "
            "commonty-storage-box --config /tmp/liar.json serve",
        )
        m.wait_for_open_port(7480)
        cloud.wait_until_succeeds(
            f"test $(journalctl -u storage-worker | grep -c 'connected {boxes[liar]['key'][:12]}') -ge 2"
        )

        # the Worker checks only copies it leased for a rebuild (it never learns
        # which pieces are siblings, docs/design/addresses.md, Repair); the other
        # boxes' rounds read the liar's copies against the owner's fingerprints,
        # count the wrong ones as missing and rebuild them elsewhere
        def rebuilt_elsewhere():
            return any(
                named[n].succeed(f"journalctl -u commonty-storage --since @{since[n]} -o cat | grep -c 'rebuilt [1-9]' || true").strip() not in ("", "0")
                for n in named
                if n != liar
            )

        until("the other boxes rebuild what it holds wrong", rebuilt_elsewhere, timeout=240)
        # nobody honest is blamed
        for n in named:
            if n != liar and fleet("status")["boxes"].get(boxes[n]["key"], {}).get("fail", 0) != 0:
                print("leases", json.dumps(fleet("status")["leases"]))
                for b in named:
                    print(b, "place", boxes[b].get("place"), named[b].succeed(
                        "python3 - <<'EOF'\n"
                        "import glob, os, struct\n"
                        f"for p in sorted(glob.glob('/data/storage/o/{owner}/keep/*')):\n"
                        "    b = open(p, 'rb').read()\n"
                        "    at = 16 + 32 + 8; rev, g = struct.unpack_from('<QQ', b, at); at += 16\n"
                        "    seen = struct.unpack_from('<%dQ' % g, b, at); at += 8 * g\n"
                        "    n, = struct.unpack_from('<Q', b, at); at += 8\n"
                        "    kept = [struct.unpack_from('<QQ', b, at + 16 * i) for i in range(n)]\n"
                        "    print('keep', os.path.basename(p)[:12], 'rev', rev, 'seen', seen, 'kept', kept, 'by', b[at + 16 * n:at + 16 * n + 32].hex()[:12])\n"
                        f"for p in sorted(glob.glob('/data/storage/o/{owner}/receipts/*')):\n"
                        "    print('receipt', os.path.basename(p)[:12], os.path.basename(p)[64:], os.path.getsize(p))\n"
                        "EOF"
                    ))
                    print(b, named[b].execute("journalctl -u commonty-storage --no-pager | grep -v 'removed 0, retained 0, bad 0' | grep repair | tail -8")[1])
                print(laptop.succeed("commonty-storage status 2>&1"))
                raise AssertionError((n, cloud.succeed("cat /tmp/mailbox")))
        fresh_read()

        # it turns honest: its own round throws the damaged pieces away, and the
        # others rebuild them. A damaged copy a commitment pins stays on the box
        # (its archive is the same damaged file: evidence, never erased), but
        # leaves the records, and the piece is rebuilt elsewhere
        m.succeed("systemctl stop liar")
        # the store is the retention authority's alone (tests/storage/retention.py):
        # the liar, as the piece server's user, wrote only through it
        m.fail("find /data/storage ! -user commonty-retention | grep .")
        m.succeed("systemctl start commonty-storage")

        at = {str(b["place"]): n for n, b in boxes.items()}

        def whole(name, bundle, k_m, piece):
            path = f"/data/storage/o/{owner}/pieces/{bundle[:2]}/{bundle}.{k_m}.{piece}"
            code, out = named[name].execute(f"sha256sum {path} | cut -d' ' -f1")
            return code == 0 and out.strip() not in tampered

        def whole_again():
            # every piece of every stripe listed on a box whose copy is not a damaged one
            newest = records()
            for bundle, (n, holders) in newest.items():
                ratio = next((p.split("/")[-1].split(".")[1] for b in named for p in pieces(b) if bundle in p), None)
                if ratio is None:
                    return False
                for piece in range(n):
                    if not any(at.get(str(place)) and whole(at[str(place)], bundle, ratio, piece) for i, place in holders if i == piece):
                        return False
            return bool(newest)

        until("repair puts every piece back", whole_again)
        fresh_read()

    with subtest("this box is mine: each member sees their own boxes, renames one, removes one and loses nothing"):
        theirs = "COMMONTY_STORAGE_DIR=/tmp/other"
        # two more devices with nothing cached, set up while every box answers
        prepare_readers(2)

        def mine(env=""):
            return json.loads(laptop.succeed(f"{env} commonty-storage mine --json"))

        def named_boxes(env=""):
            return [(b["id"], b["name"]) for b in mine(env)["boxes"]]

        def listed():
            out = laptop.succeed(f"curl -sf -X POST -d '{{}}' {relay}/storage/mine-list")
            return json.loads(out)["records"]

        assert named_boxes() == [] and named_boxes(theirs) == [] and listed() == []
        laptop.succeed(f"{theirs} commonty-storage mine add b1 cupboard")
        # what the other member sees, as bytes, before and after the first adds boxes
        before = laptop.succeed(f"{theirs} commonty-storage mine --json")
        # the box taken off later is the liar, honest again: the damaged copies it
        # keeps as evidence (pinned) still take its disk, so no piece of their
        # stripes may move onto it, while any other box can take its pieces. The
        # box kept is a1, or a2 when a1 was the liar. With home-loss protection
        # off (src/protection.rs) nothing is kept as evidence: the liar holds no
        # copy any more, and the other box of its home is the one taken off
        other_a = "a2" if liar == "a1" else "a1"
        gone, keeper = (liar, other_a) if pieces(liar) else (other_a, liar)
        laptop.succeed(f"commonty-storage mine add {keeper} attic")
        laptop.succeed(f"commonty-storage mine add {gone} garage")
        laptop.fail(f"commonty-storage mine add {gone} again")
        assert sorted(named_boxes()) == sorted([(keeper, "attic"), (gone, "garage")]), mine()
        assert all(b["up"] for b in mine()["boxes"]), mine()
        assert laptop.succeed(f"{theirs} commonty-storage mine --json") == before
        assert named_boxes(theirs) == [("b1", "cupboard")]

        # anyone may read the Worker's list: one length, no owner, no device, no box
        sealed_list = listed()
        assert len(sealed_list) == 3, sealed_list
        assert all(len(r["sealed"]) == 518 for r in sealed_list), sealed_list
        said = json.dumps(sealed_list)
        for secret in [owner, other, "attic", "garage", "cupboard", *(boxes[n]["key"] for n in named)]:
            assert secret not in said, secret

        laptop.succeed(f"commonty-storage mine rename {keeper} loft")
        assert sorted(named_boxes()) == sorted([(keeper, "loft"), (gone, "garage")])
        assert laptop.succeed(f"{theirs} commonty-storage mine --json") == before
        assert len(listed()) == 3

        # removing it: this owner's pieces move off it, the other owner's stay
        others_on_b2 = space(gone, other)
        on_b2 = pieces(gone)
        assert on_b2, f"{gone} holds pieces of the first owner"
        print(laptop.succeed(f"commonty-storage mine remove {gone}"))
        assert named_boxes() == [(keeper, "loft")]

        # the pieces the newest records list on a box (a copy a commitment pins
        # stays on it, retained, outside the records, until the pin expires)
        def listed_on(name):
            return {(b, i) for b, (_, hs) in records().items() for i, place in hs if str(place) == str(boxes[name]["place"])}

        def drained():
            laptop.succeed("commonty-storage mine")
            return not listed_on(gone)

        try:
            until(f"the first owner's pieces off {gone}", drained)
        except Exception:
            # what is left, and what the device thinks of it, for whoever reads the log
            print(named[gone].succeed(f"cd /data/storage/o/{owner} && find . -type f -printf '%p %s %TT\\n' | sort"))
            print(laptop.execute("commonty-storage mine; commonty-storage status 2>&1")[1])
            print(records(), {n: sorted(pieces(n)) for n in named})
            raise
        assert space(gone, other) == others_on_b2
        # every stripe still has all its pieces, whole, on the other boxes
        assert whole_again(), records()
        fresh_read()
        # its record stays, marked removed and sealed like any: nothing new goes there
        assert len(listed()) == 3
        laptop.succeed("commonty-storage mine")
        laptop.succeed("head -c 3000000 /dev/urandom > /tmp/later", "commonty-storage put /tmp/later later")
        laptop.succeed("commonty-storage sync", "commonty-storage mine")
        assert not listed_on(gone), records()
        # the spare still counts: a box lost, everything reads
        named[keeper].succeed("systemctl stop commonty-storage")
        files.append("later")
        fresh_read()
        named[keeper].succeed("systemctl start commonty-storage")

    with subtest("a box's storage killed again and again: left down, files read, and back whole"):
        # the kept box, just started again above, answering before the readers ask it
        named[keeper].wait_until_succeeds(
            "journalctl -u commonty-storage --since \"$(systemctl show -p ActiveEnterTimestamp --value commonty-storage)\" | grep -q 'serving '"
        )
        prepare_readers(2)

        def held_names():
            return {p for n in named for p in pieces(n)}

        # every piece somewhere (spare copies the kept box's stop above left may come and go)
        settled = held_names()
        assert settled
        victim = max([n for n in named if n != gone], key=lambda n: len(pieces(n)))
        m = named[victim]

        def hashes():
            return set(m.succeed(f"cd /data/storage/o/{owner} && find pieces -type f -exec sha256sum {{}} + | cut -d' ' -f1").split())

        before = hashes()
        assert before
        # as systemd-oomd kills it: SIGKILL to the whole service, each time it is back
        killed = ""
        for _ in range(12):
            # running again under a new invocation, or left down
            m.wait_until_succeeds(
                "systemctl is-failed --quiet commonty-storage || "
                "(systemctl is-active --quiet commonty-storage && "
                f"test \"$(systemctl show -p InvocationID --value commonty-storage)\" != '{killed}')",
                timeout=60,
            )
            if m.succeed("systemctl show -p Result --value commonty-storage").strip() == "start-limit-hit":
                break
            killed = m.succeed("systemctl show -p InvocationID --value commonty-storage").strip()
            m.execute("systemctl kill -s KILL commonty-storage")
        assert m.succeed("systemctl show -p Result --value commonty-storage").strip() == "start-limit-hit"
        assert m.succeed("systemctl show -p ActiveState --value commonty-storage").strip() == "failed"
        # the box runs on without it; the others serve its pieces
        fresh_read()
        # the hourly retry: it starts, and what it holds is as it was or dropped as
        # a spare copy, never damaged
        m.succeed("systemctl start commonty-shed-retry.service")
        m.wait_for_open_port(7480)
        assert hashes() <= before
        # the same pieces, one copy each, whichever box a rebuilt one stayed on
        until("every piece held again", lambda: held_names() >= settled)
        fresh_read()


def removal():
    second_owner()

    with subtest("an admin removes a member: refused at once, nothing erased without a terminal purge, the other member as before"):
        theirs = "COMMONTY_STORAGE_DIR=/tmp/other"
        a1.wait_for_open_port(7480)
        prepare_readers(2)

        # the second member's devices with nothing cached, set up while it is a member
        def their_device(d):
            env = f"COMMONTY_STORAGE_DIR={d}"
            laptop.succeed(f"echo {nix['other_recovery']} | {env} commonty-storage init --recover -")
            laptop.succeed(f"{env} commonty-storage worker {nix['workerKey']}")
            for name, b in boxes.items():
                laptop.succeed(
                    f"{env} commonty-storage boxes add {spec(name)} "
                    f"--region {b['region']} --home {b['homeName']} --name {name}"
                )
            return env

        before, after = their_device("/tmp/theirs1"), their_device("/tmp/theirs2")
        laptop.succeed(f"{before} commonty-storage sync", f"{before} commonty-storage get theirs /tmp/still")
        laptop.succeed("cmp /tmp/theirs /tmp/still")
        laptop.succeed(f"{theirs} commonty-storage sync")
        laptop.succeed("head -c 1000000 /dev/urandom > /tmp/after", "commonty-storage put /tmp/after after")
        laptop.succeed("commonty-storage sync")
        files.append("after")
        assert sum(1 for n in named if space(n, other).strip()) >= 3

        # the first member, the fleet's admin, removes the second in the users log
        cloud.succeed(
            f"umask 077; echo {nix['owner_seed']} > /root/ann.seed; echo {nix['other_root_seed']} > /root/bob.seed; "
            "commonty-users-local remove http://127.0.0.1:8788 ann=@/root/ann.seed bob=@/root/bob.seed"
        )

        def seen_by_all():
            return all(
                m.execute("journalctl -u commonty-storage -o cat | grep -q 'legacy member(s) removed'")[0] == 0
                for m in named.values()
            )

        until("every box sees the removal", seen_by_all, timeout=60)
        # from here on no box changes its space but to erase it
        held_theirs = {n: space(n, other) for n in named}
        theirs_bytes = {
            n: int(m.succeed(f"find /data/storage/o/{other} -type f -printf '%s\\n' | awk '{{s+=$1}} END {{print s+0}}'").strip())
            for n, m in named.items()
        }
        # its device with nothing cached reads nothing; one that writes stores nothing
        laptop.fail(f"{after} commonty-storage sync && {after} commonty-storage get theirs /tmp/refused")
        laptop.succeed("head -c 500000 /dev/urandom > /tmp/more")
        laptop.execute(f"{theirs} commonty-storage put /tmp/more more; {theirs} commonty-storage sync")
        # nor will the Worker relay for it, or tell it anything; the first member it still answers
        until(
            "the Worker refuses the removed member",
            lambda: laptop.execute(f"{theirs} commonty-storage fleet status --worker {relay}")[0] != 0,
            timeout=30,
        )
        fleet("status")
        # nothing is erased before the grace: its pieces wait, refused
        for n in named:
            assert space(n, other) == held_theirs[n], n
        # the first member reads as before
        fresh_read()

        # Past the old grace nothing is erased either. Even a terminal account
        # purge is not evidence of expiry of the mandatory storage retention.
        # With and without home-loss protection: a space goes only by an accepted
        # purge in the users log (removed.rs), and there is none here
        time.sleep(65)  # the boxes' old grace (removedGrace, storage.nix) and a little
        for n in named:
            assert space(n, other) == held_theirs[n], n
        for n, m in named.items():
            # the members an admin removed, in the server's own state (stateDir)
            m.succeed(f"grep -q {other} /data/storage-state/removed.json")
        laptop.fail(f"{after} commonty-storage sync && {after} commonty-storage get theirs /tmp/refused")
        # the first member's files all read, from a device with nothing cached
        fresh_read()
        status = fleet("status")
        assert list(status["owners"]) == [owner], status

    with subtest("replacing the recovery key: the old one is refused, the new one and the devices open everything"):

        a1.wait_for_open_port(7480)
        cloud.wait_until_succeeds("test $(journalctl -u storage-worker | grep -c 'connected ') -ge 4", timeout=120)

        def device_from(d, key, refused=False):
            env = f"COMMONTY_STORAGE_DIR={d}"
            laptop.succeed(f"echo {key} | {env} commonty-storage init --recover - --account {owner} --name {d.rsplit('/', 1)[-1]}")
            laptop.succeed(f"{env} commonty-storage worker {nix['workerKey']}")
            for name, b in boxes.items():
                add = (
                    f"{env} commonty-storage boxes add {spec(name)} "
                    f"--region {b['region']} --home {b['homeName']} --name {name}"
                )
                # a key the boxes refuse may not get as far as adding them
                if refused:
                    laptop.execute(add)
                else:
                    laptop.succeed(add)
            return env

        def reads_all(env):
            for f in files:
                laptop.succeed(f"{env} commonty-storage get {f} /tmp/out-{f}", f"cmp /tmp/{f} /tmp/out-{f}")

        # a device of the account from before, set up with the old key alone: no
        # device approved it, so it is not vouched for and the hand-over leaves it out
        before = device_from("/tmp/before-key", nix["recovery"])
        laptop.succeed(f"{before} commonty-storage sync")
        # the users service first: the boxes take a chain only at the root its
        # log holds, so the old key's chain is refused from then on
        made = laptop.succeed("commonty-storage devices new-recovery").strip()
        made_seed = laptop.succeed(f"echo {made} | commonty-storage devices root-seed").strip()
        # seeds never on the command line: the old one from a private file, the new from stdin
        cloud.fail(f"commonty-users-local rotate http://127.0.0.1:8788 ann={nix['owner_seed']} {made_seed}")
        cloud.succeed(f"echo {made_seed} | commonty-users-local rotate http://127.0.0.1:8788 ann=@/root/ann.seed -")
        # past the boxes' wait before they ask the log again after a mismatch
        time.sleep(3)
        # the hand-over, re-sealing left for the next sync: the state a crash
        # right after the boxes took it leaves
        out = laptop.succeed(f"printf '%s\\n%s\\n' {nix['recovery']} {made} | commonty-storage devices replace-recovery --recovery - --to - --later --boxes-only")
        new_key = re.search(r"CRK1(-[0-9A-Z]{1,5})+", out)
        assert new_key, out
        new_key = new_key.group(0)
        assert new_key != nix["recovery"] and new_key == made
        assert "re-sealing runs at the next sync" in out, out
        left = [l for l in out.splitlines() if l.startswith("Left out of the new key:")]
        assert left and "before-key" in left[0], out
        # the old key sets up nothing: every box and the Worker refuse its root,
        # so a device set up from it reaches no box (a sync with no box reached
        # is not an error: the device is offline) and is never added
        old = device_from("/tmp/old-key", nix["recovery"], refused=True)
        out = laptop.execute(f"{old} commonty-storage sync 2>&1")[1]
        print(out)
        laptop.fail(f"{old} commonty-storage get note /tmp/out-old")
        # mid re-seal, the new key opens every file, and so do the devices
        fresh = device_from("/tmp/new-key", new_key)
        laptop.succeed(f"{fresh} commonty-storage sync")
        reads_all(fresh)
        reads_all("COMMONTY_STORAGE_DIR=/root/.local/share/commonty-storage")
        # the device the old key alone set up gets nothing written from now on
        laptop.execute(f"{before} commonty-storage sync")
        # the re-seal resumes at the next sync and finishes
        laptop.succeed("test -e /root/.local/share/commonty-storage/resync")
        laptop.succeed("commonty-storage sync")
        laptop.fail("test -e /root/.local/share/commonty-storage/resync")
        reads_all(fresh)
        # a second replacement by the old key is refused
        laptop.fail(f"echo {nix['recovery']} | commonty-storage devices replace-recovery --recovery - --boxes-only")
        # nor does the old key take the account back anywhere
        laptop.fail(f"echo {nix['recovery']} | commonty-storage devices recover-account --recovery - --yes")
        # and no device the old key set up was ever added
        listed_devices = laptop.succeed("commonty-storage sync && commonty-storage devices")
        assert "old-key" not in listed_devices, listed_devices
        before_line = [l for l in listed_devices.splitlines() if "before-key" in l]
        assert all("(retired)" in l for l in before_line), listed_devices


run_parts({"homes": homes, "losses": losses, "removal": removal})

# what every serving process of a box took at most, through all of the
# above (a member removed while a device syncs, restarts, repairs): well
# under the quarter of memory the storage slice may have. One run of an
# unbounded server reached it and the box went down (2026-12-20)
for n, m in named.items():
    peak, most = (int(m.succeed(f"systemctl show -P {p} commonty-storage.slice").strip()) for p in ["MemoryPeak", "MemoryMax"])
    assert peak < most // 2, f"{n}: storage took {peak >> 20} MiB at most, of {most >> 20}"

with subtest("the Worker kept no box's address, and the boxes found each other from their own records"):
    # docs/design/addresses.md: no row of any object holds an address a box
    # spoke from or answers on (the canary), and every box's book holds the
    # others' records, as they signed them
    rows = laptop.succeed(f"curl -sf {relay}/test/rows")
    for spelled in ["198.51.100.", "203.0.113.", "10.1.0.", "192.168.", '"addrs"', '"relay_sig"']:
        assert spelled not in rows, spelled
    for n, m in named.items():
        # the Worker's list asked for and the book pulled again, at once
        m.succeed("systemctl restart commonty-storage.service")
    for n, m in named.items():
        keys = " && ".join(f"grep -q {boxes[o]['key']} /var/lib/storage-key/reach-book" for o in named)
        m.wait_until_succeeds(keys, timeout=300)
