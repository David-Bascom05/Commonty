import base64
import json
import shlex
import time

ID = "0123456789abcdef"
NODE = "craft.dana"
CONF = "/run/cut/config.json"
STATE = "/var/lib/commonty-compute"
GIB = 1 << 30
seq = [0]


def order(o):
    seq[0] += 1
    env = box.succeed(f"echo {shlex.quote(json.dumps(o))} | sign-order {seq[0]}").strip()
    return json.loads(box.succeed(f"echo {shlex.quote(env)} | commonty-compute-box order {CONF}"))


def asked(what):
    # as the network service asks for its owner's devices
    out = box.execute(f"echo {shlex.quote(json.dumps(dict(what, node=NODE)))} | timeout 200 commonty-compute-box game {CONF}")[1]
    try:
        return json.loads(out)
    except ValueError:
        return {"error": out}


def ok(what):
    a = asked(what)
    assert "ok" in a, (what, a)
    return a["ok"]


def up(when, timeout=240):
    until = time.time() + timeout
    while time.time() < until:
        a = asked({"req": {"do": "status"}}).get("ok", {})
        if a.get("spec") and a["status"]["status"] == "running":
            return a
        time.sleep(1)
    box.execute("journalctl --no-pager -u commonty-compute | tail -40 >&2; cat /run/cut/log >&2")
    raise AssertionError(f"{when}: the game is not up")


def all_of_it():
    """What must stay, by its bytes, and each backup's (its number to its sum)"""
    said = ok({"req": {"do": "command", "line": "sums"}})["answer"]
    line = [x for x in said.splitlines() if "sums " in x][0].split("sums ")[1].split()
    kept = dict(
        files=line[0],
        others=line[1],
        user=line[2],
        settings=ok({"box": {"do": "settings"}}),
        mods=[m["name"] for m in ok({"req": {"do": "mods"}})["mods"] if m["on"]],
    )
    backups = dict(b.split("=") for b in line[3].split(","))
    listed = [b["save"] for b in ok({"box": {"do": "backups"}})["backups"]]
    assert listed == [int(n) for n in backups], (listed, backups)
    return kept, backups


def the_same(before, when):
    """All of it as before. The game's stop backs its world up, and the three
    newest backups are kept: the two before that one are the ones there were"""
    kept, backups = all_of_it()
    assert kept == before[0], (when, kept, before[0])
    older = sorted(before[1])[-2:]
    assert {n: backups.get(n) for n in older} == {n: before[1][n] for n in older}, (when, backups, before[1])


def record():
    return json.loads(box.succeed(f"cat {STATE}/state.json"))["computers"][ID]


def aside():
    return box.succeed(f"cd {STATE}/computers/{ID} && ls | grep root.qcow2.old || true").split()


def other():
    """An image the server is not made from offered"""
    if not ok({"req": {"do": "status"}})["renew"]:
        at = box.succeed("readlink /var/lib/images/games.qcow2").strip()
        offer(next(i for i in images if i != at))
    assert ok({"req": {"do": "status"}})["renew"] is True


def offer(path):
    box.succeed(f"ln -sfn {path} /var/lib/images/next && mv -T /var/lib/images/next /var/lib/images/games.qcow2")


def rebuild():
    # as the app asks: the game stopped its own way first
    ok({"req": {"do": "stop"}})
    return ok({"box": {"do": "rebuild", "again": True}})


def settled(generation, timeout=240):
    until = time.time() + timeout
    while record()["generation"] != generation:
        assert time.time() < until, "it was not rebuilt"
        time.sleep(1)


box.start()
box.wait_for_unit("commonty-compute.service")
old, new = box.succeed("cat /etc/commonty-test/images").split()
# the new image under three names, each another image to the box, so that every
# rebuild below is to one the server is not made from
images = [f"/var/lib/images/{n}.qcow2" for n in ("one", "two")]
box.succeed(f"cp --reflink=auto {new} {images[0]} && ln {images[0]} {images[1]} && ln {images[0]} /var/lib/images/three.qcow2")
box.succeed("ssh-keygen -q -t ed25519 -N '' -C dana@laptop -f /root/k")
key = box.succeed("cat /root/k.pub").strip()

with subtest("a server of 0.48 with a world, settings, a mod and two backups"):
    net = dict(network="ab" * 32, node=NODE)
    order(dict(do="create", user="dana", ssh_keys=[key], settings=dict(
        id=ID, name="craft", os="games", cpuMillis=1000, memory=GIB, rootBytes=8 * GIB, homeBytes=GIB,
        where="any", nested=False, networks=[net])))
    game = json.loads(box.succeed("cat /etc/commonty-test/game.json"))
    ok({"box": {"do": "configure", "settings": {"game": {"custom": game}, "settings": {"MOTD": "Dana's own"}, "auto_stop": False}}})
    order(dict(do="start", id=ID))
    up("made")
    ok({"req": {"do": "mod-install", "name": "own.jar", "bytes_b64": base64.b64encode(b"a mod").decode()}})
    ok({"req": {"do": "save"}})
    ok({"req": {"do": "command", "line": "grow"}})
    ok({"req": {"do": "save"}})
    first = all_of_it()
    assert len(first[1]) == 2 and first[0]["mods"] == ["own.jar"], first
    assert (first[0]["others"], first[0]["user"]) == ("0", "999:999"), first
    # its runner knows nothing of what came after
    assert "error" in asked({"req": {"do": "mod-order", "names": ["own.jar"]}})
    assert asked({"req": {"do": "status"}})["ok"]["renew"] is False

with subtest("rebuilt: all of it is there and the game runs, on the new system"):
    offer(images[0])
    assert ok({"req": {"do": "status"}})["renew"] is True
    box.succeed("touch /run/cut/on")
    rebuild()
    settled(2)
    box.succeed("rm /run/cut/on")
    up("rebuilt")
    the_same(first, "rebuilt")
    said = asked({"req": {"do": "mod-order", "names": ["own.jar"]}})
    assert "unknown variant" not in json.dumps(said), said
    assert aside() == []
    steps = int(box.succeed("cat /run/cut/calls"))
    print(box.succeed("cat /run/cut/log"))
    assert steps >= 8, steps

ends = {"old": 0, "new": 0}
for cut, n in [("before", n) for n in range(1, steps + 1)] + [("after", steps)]:
    with subtest(f"the power gone {cut} step {n} of {steps}"):
        other()
        was, before = record(), all_of_it()
        box.succeed(f"rm -f /run/cut/calls /run/cut/log /run/cut/done /run/cut/before /run/cut/after; echo {n} > /run/cut/{cut}; touch /run/cut/on")
        rebuild()
        box.wait_until_succeeds("test -e /run/cut/done", timeout=180)
        # the service comes back by itself, as after a boot, and starts it
        up(f"{cut} {n}")
        the_same(before, f"{cut} {n}")
        now = record()
        same = (now["generation"], now["backing"]) == (was["generation"], was["backing"])
        ends["old" if same else "new"] += 1
        assert aside() == [], "the old one is back in its place, or gone"
print(ends)
assert ends["old"] > 0, ends
box.succeed("rm -f /run/cut/before /run/cut/after /run/cut/on")

with subtest("a disk too small for the image: refused, and the game runs again"):
    offer("/var/lib/images/three.qcow2")
    was, before = record(), all_of_it()
    size = int(box.succeed(f"stat -c %s {new}"))
    left = int(box.succeed("zfs get -Hp -o value available tank/data"))
    box.succeed(f"zfs set refreservation={left - size} tank/hold")
    pid = box.succeed(f"systemctl show -P MainPID commonty-computer-{ID}.service")
    rebuild()
    box.wait_until_succeeds("journalctl --no-pager -u commonty-compute | grep -q 'not rebuilt: .*no room for the'", timeout=60)
    up("too small")
    assert box.succeed(f"systemctl show -P MainPID commonty-computer-{ID}.service") == pid, "its VM was left running"
    the_same(before, "too small")
    assert record()["generation"] == was["generation"]
    box.fail(f"ls {STATE}/images | grep part")
    box.succeed("zfs set refreservation=none tank/hold")

with subtest("the disk full as the new system disk is made: the old one runs again"):
    before = all_of_it()
    box.succeed("rm -f /run/cut/calls /run/cut/log; touch /run/cut/on /run/cut/fill")
    failed = "journalctl --no-pager -u commonty-compute | grep -c 'not rebuilt: '"
    times = int(box.succeed(failed))
    rebuild()
    box.wait_until_succeeds(f"test $({failed}) -gt {times}", timeout=240)
    box.succeed("rm -f /run/cut/on /run/cut/fill")
    up("full")
    the_same(before, "full")
    assert record()["generation"] == was["generation"]
    assert aside() == []

with subtest("and once there is room, it is rebuilt"):
    before = all_of_it()
    rebuild()
    settled(was["generation"] + 1)
    up("at last")
    the_same(before, "at last")
