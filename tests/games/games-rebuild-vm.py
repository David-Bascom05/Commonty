import base64, hashlib, json, shlex, time

ID = "0123456789abcdef"
NODE = "craft.alice"
CONF = "/etc/commonty-compute/config.json"
STATE = "/var/lib/commonty-compute"
DISKS = f"{STATE}/computers/{ID}"
UNIT = f"commonty-computer-{ID}.service"
GIB = 1 << 30
seq = [0]


def order(o):
    seq[0] += 1
    env = box.succeed(f"echo {shlex.quote(json.dumps(o))} | sign-order {seq[0]}").strip()
    return json.loads(box.succeed(f"echo {shlex.quote(env)} | commonty-compute-box order {CONF}"))


def game(**what):
    # as the network service asks, for the server's owner
    line = shlex.quote(json.dumps(dict(node=NODE, **what)))
    return json.loads(box.succeed(f"echo {line} | commonty-compute-box game {CONF}", timeout=240))


def ask(**req):
    a = game(req=req)
    assert "ok" in a, (req, a)
    return a["ok"]


def inside(cmd):
    # the guest agent runs commands with an empty PATH
    cmd = "PATH=/run/current-system/sw/bin; " + cmd
    return box.succeed(f"guest-exec 62500 {ID} - /run/current-system/sw/bin/sh -c {shlex.quote(cmd)}").strip()


def until(what, f, limit=300):
    end = time.monotonic() + limit
    while time.monotonic() < end:
        try:
            if f():
                return
        except Exception as e:  # not up yet
            print(f"{what}: {e}")
        time.sleep(1)
    guest_says()
    raise Exception(f"not in {limit} s: {what}")


def guest_says():
    # why a wait failed, into the log: the box's words, the guest's console
    # since it was made, and what its agent says of it, if that answers
    box.execute("journalctl --no-pager -u commonty-compute | tail -40 >&2")
    box.execute("echo 'the guest, its console:' >&2; tail -n 300 /var/log/guest-console >&2")
    look = "PATH=/run/current-system/sw/bin; systemctl list-jobs --no-pager; systemctl --failed --no-pager; systemctl status --no-pager -l commonty-game; journalctl -b --no-pager -u commonty-game | tail -n 40; findmnt /home; ls -la /home"
    box.execute(f"echo 'the guest, from inside:' >&2; timeout 90 guest-exec 62500 {ID} - /run/current-system/sw/bin/sh -c {shlex.quote(look)} >&2", timeout=100)


def status():
    a = game(req=dict(do="status"))
    assert "ok" in a, f"the status asked, answered: {a}"
    return a["ok"]


def plays():
    def runs():
        s = status()
        up = (s.get("status") or {}).get("status") == "running"
        if not up:
            print(f"the game is not up: {s}")
        return up
    until("the game runs", runs)


def record():
    return json.loads(box.succeed(f"cat {STATE}/state.json"))["computers"][ID]


def offer(name):
    # moved whole, as a box release does
    box.succeed(f"mkdir -p /var/lib/offered && ln -sfn /etc/commonty-test/{name}.qcow2 /var/lib/offered/next && mv -T /var/lib/offered/next /var/lib/offered/games.qcow2")


MOTD = "grep '^motd=' /home/container/server.properties"
OWNERS = "find /home/container /home/commonty-game -printf '%U:%G\\n' | sort -u"


def backups():
    return {b["save"]: b["bytes"] for b in ask(do="backups")["backups"]}


def all_there():
    plays()
    assert inside("cat /home/container/world/level") == "played"
    assert inside(MOTD) == "motd=dana's own"
    assert inside("base64 -w0 /home/container/mods/better.jar") == MOD
    assert [m["name"] for m in ask(do="mods")["mods"]] == ["better.jar"]
    assert backups() == SAVES
    # the same user by number, on every file, and the runner is that user
    assert inside("id -u container; id -g container") == USER, inside("id container")
    assert inside(OWNERS) == USER.replace("\n", ":")
    assert game(box=dict(do="settings"))["ok"]["settings"]["MOTD"] == "dana's own"
    box.succeed(f"test \"$(ls {DISKS} | grep -c '^root')\" = 1")
    box.fail(f"ls {STATE}/images | grep part")


def asks_rebuild():
    # the app has the game save and stop first; the backups of then are the
    # ones to be there after
    global SAVES
    ask(do="stop")
    SAVES = backups()
    assert len(SAVES) >= 2, SAVES
    assert game(box=dict(do="rebuild"))["ok"]["rebuilding"] is True


def power_off(when):
    # the service at the moment `when` first holds, then what it ran, and
    # what was only in memory; then the box is on again
    box.succeed(
        "pid=$(systemctl show -P MainPID commonty-compute.service); "
        f"while [ $SECONDS -lt 170 ]; do if {when}; then kill -9 $pid; cut=1; break; fi; done; [ \"$cut\" = 1 ]", timeout=200)
    for unit in (UNIT, f"commonty-computer-{ID}-img.service"):
        box.execute(f"systemctl kill -s KILL {unit}")
        box.wait_until_fails(f"systemctl is-active {unit}")
    box.succeed(f"rm -rf /run/commonty-compute/{ID} && systemctl reset-failed && systemctl start commonty-compute.service")


start_all()
offer("released")
box.wait_for_unit("commonty-storage.service")
box.succeed("systemctl restart commonty-compute.service")
box.wait_for_unit("commonty-compute.service")
box.wait_until_succeeds("test -S /run/commonty-compute/game.sock")

# the records (alice's network, craft placed on this box), told to the storage
# service's feed socket until it has them
box.succeed("mkdir -p /tmp/b && systemd-run --setenv=PATH=/run/current-system/sw/bin --unit issue -- commonty-privnet issue /run/commonty-feed/sock /tmp/b")
box.wait_until_succeeds("test -s /tmp/b/ids")
net = dict(line.split() for line in box.succeed("cat /tmp/b/ids").strip().splitlines())["alice-Member"]

# the creating device's key: the box takes no server without one
box.succeed("ssh-keygen -q -t ed25519 -N '' -C dana@a -f /root/k")
key = box.succeed("cat /root/k.pub").strip()

with subtest("a server on 0.48's image, with a world, settings, a mod and two backups"):
    order(dict(do="create", user="dana", ssh_keys=[key], settings=dict(
        id=ID, name="craft", os="games", cpuMillis=1000, memory=GIB, rootBytes=8 * GIB, homeBytes=GIB,
        where="any", nested=False, networks=[dict(network=net, node=NODE)])))
    kept = json.loads(box.succeed("cat /etc/commonty-test/settings.json"))
    a = game(box=dict(do="configure", number=1, settings=kept))
    assert "ok" in a, a
    until("it is started", lambda: order(dict(do="start", id=ID)))
    plays()
    # its runner is 0.48's, which knows no mods by file
    assert "files" not in ask(do="mods")
    MOD = base64.b64encode(b"a mod's own bytes").decode()
    ask(do="mod-install", name="better.jar", bytes_b64=MOD)
    ask(do="save")
    inside("echo played > /home/container/world/level")
    ask(do="save")
    SAVES = backups()
    assert len(SAVES) == 2, SAVES
    USER = inside("id -u container; id -g container")
    assert USER == "999\n999", USER
    all_there()

with subtest("no rebuild while the box has nothing newer"):
    assert status()["renew"] is False
    assert "newest already" in game(box=dict(do="rebuild"))["error"]

# an image larger than any disk here (its file has holes): the box is as full
# to it as a full disk, and the test's host stays as it is
box.succeed("truncate -s 15T /var/lib/offered/huge.qcow2 && ln -sfn huge.qcow2 /var/lib/offered/next && mv -T /var/lib/offered/next /var/lib/offered/games.qcow2")

with subtest("a disk with no room: refused, nothing left of it, and the game runs as before"):
    assert status()["renew"] is True
    asks_rebuild()
    until("its owner is told", lambda: "no room" in (status()["rebuildFailed"] or ""))
    all_there()
    assert record()["generation"] == 1

offer("new")

with subtest("the power goes before the record is written: the old system disk, and all of it there"):
    asks_rebuild()
    power_off(f"[ -e {DISKS}/root.qcow2.old-1 ]")
    box.wait_for_unit("commonty-compute.service")
    all_there()
    assert record()["generation"] == 1
    assert "files" not in ask(do="mods")

with subtest("the power goes after it, before the start: the new one, and all of it there"):
    asks_rebuild()
    power_off(f"grep -q '\"generation\": 2' {STATE}/state.json")
    box.wait_for_unit("commonty-compute.service")
    all_there()
    assert record()["generation"] == 2
    assert status()["renew"] is False
    assert ask(do="mods")["files"] is True

with subtest("a rebuild nothing stops, onto the next image"):
    # the same system under another name is a newer image to the box
    box.succeed("cp -L /etc/commonty-test/new.qcow2 /var/lib/offered/later.qcow2 && ln -sfn later.qcow2 /var/lib/offered/next && mv -T /var/lib/offered/next /var/lib/offered/games.qcow2")
    asks_rebuild()
    until("it is rebuilt", lambda: record()["generation"] == 3)
    all_there()
    assert status()["rebuildFailed"] is None

with subtest("and it still saves"):
    # a world nobody changed since is in the newest backup already
    assert ask(do="save")["save"] == max(SAVES)
    assert backups() == SAVES
    inside("echo 'played on' > /home/container/world/level")
    n = ask(do="save")["save"]
    assert n > max(SAVES) and max(backups()) == n, (n, backups())
    assert inside(f"cat /home/commonty-game/saves/{n:012d}/world/level") == "played on"


def refused(o):
    try:
        order(o)
    except Exception:
        return True
    return False


with subtest("it moves to another box: here the same one, which holds nothing of it any more"):
    settings = record()["settings"]
    plays()
    inside("echo played > /home/container/world/level")
    order(dict(do="leave", id=ID))
    assert record()["moving"] == "leaving"
    assert status()["vm"] is False
    # kept off, also by a box started again
    assert refused(dict(do="start", id=ID))
    box.succeed("systemctl restart commonty-compute.service")
    box.wait_until_succeeds("test -S /run/commonty-compute/game.sock")
    assert refused(dict(do="start", id=ID))
    box.fail(f"systemctl is-active {UNIT}")
    [last] = game(box=dict(do="backups"))["ok"]["backups"]
    assert last["final"] is True, last
    got = game(box={"do": "backup-get", "save": last["save"], "offset": 0})["ok"]
    assert got["end"] is True, got["total"]
    world = base64.b64decode(got["bytes_b64"])
    assert hashlib.sha256(world).hexdigest() == last["sha256"]
    order(dict(do="delete", id=ID))
    order(dict(do="purge", id=ID))

    order(dict(do="create", user="dana", ssh_keys=[key], arriving=True, settings=settings))
    assert "ok" in game(box=dict(do="configure", number=9, settings=kept))
    until("it is started for its world", lambda: order(dict(do="start", id=ID)))
    until("its game is installed", lambda: status().get("arrival") == "ready")
    # nothing plays before its world is there, and a damaged one is not kept
    assert "moving" in game(req=dict(do="start"))["error"]
    assert refused(dict(do="arrive", settings=settings))
    put = {"do": "backup-put", "offset": 0, "bytes_b64": got["bytes_b64"], "end": True}
    assert "whole" in game(box=dict(put, sha256="0" * 64))["error"]
    save = game(box=dict(put, sha256=last["sha256"]))["ok"]["save"]
    ask(do="move-in", save=save)
    until("its world is read back", lambda: status()["arrived"])
    assert inside("cat /home/container/world/level") == "played"
    assert "== up" not in str(ask(do="console", after=0))
    order(dict(do="arrive", settings=settings))
    assert status()["vm"] is False
    order(dict(do="start", id=ID))
    plays()
    assert "moving" not in record()
    SAVES = backups()
    all_there()
