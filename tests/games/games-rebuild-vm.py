import base64, json, shlex, time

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

with subtest("planned stops, with 0.48's runner: a restart, and downtime that ends by itself"):

    def clock():
        return int(box.succeed("date +%s"))

    def plan(**what):
        a = game(box=dict(do="plan-set", plan=what))
        assert "ok" in a, a

    first = max(SAVES)
    at = clock() // 60 + 2
    plan(restarts=[dict(at=at % 1440)], warn=[1])
    assert status()["planned"]["next"] == dict(kind="restart", at=at * 60), status()
    until("it is saved and restarted", lambda: clock() > at * 60 and max(backups()) > first)
    until("the restart is over", lambda: status()["planned"]["next"]["at"] == (at + 1440) * 60)
    plays()

    began = clock()
    plan(down=[{"from": began + 5, "until": began + 240, "why": "New map"}])
    until("it is off", lambda: status()["asleep"])
    s = status()
    assert s["planned"]["off"] == dict(until=began + 240, why="New map"), s
    # its network's word that a player came does not start it
    woken = box.succeed(f"echo '{json.dumps(dict(node=NODE))}' | commonty-compute-box wake {CONF}")
    assert "is down until" in woken, woken
    until("it is up again by itself", lambda: status()["vm"], limit=400)
    assert clock() >= began + 240
    plays()
    assert status()["planned"]["off"] is None and not status()["planned"]["failed"], status()
    plan()
    SAVES = backups()
    all_there()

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
    ask(do="save")
    assert max(backups()) > max(SAVES)
