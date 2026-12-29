import json, shlex, time

A, B = "0123456789abcdef", "fedcba9876543210"
CONF = "/etc/commonty-compute/config.json"
GIB = 1 << 30
seq = [0]

def order(o):
    seq[0] += 1
    env = box.succeed(f"echo {shlex.quote(json.dumps(o))} | sign-order {seq[0]}").strip()
    return json.loads(box.succeed(f"echo {shlex.quote(env)} | commonty-compute-box order {CONF}"))

def settings(cid, name, node, os="nixos", cpu=1000):
    return dict(id=cid, name=name, os=os, cpuMillis=cpu, memory=GIB, rootBytes=8 * GIB,
                homeBytes=GIB, where="any", nested=False, networks=[dict(network=net, node=node)])

def inside(uid, cid, cmd, stdin="-"):
    # the guest agent runs commands with an empty PATH
    cmd = "PATH=/run/current-system/sw/bin; " + cmd
    return f"guest-exec {uid} {cid} {stdin} /run/current-system/sw/bin/sh -c {shlex.quote(cmd)}"

start_all()
box.wait_for_unit("commonty-compute.service")
box.wait_for_unit("commonty-storage.service")

with subtest("the storage service hands the attach socket to the compute group"):
    box.wait_until_succeeds("journalctl -u commonty-storage -o cat | grep -q 'VMs attach at /run/commonty-network/attach.sock'", timeout=120)
    box.succeed("test \"$(stat -c %G /run/commonty-network/attach.sock)\" = commonty-compute")
    box.fail("journalctl -u commonty-storage -o cat | grep -q 'the attach socket'")

# the records (alice's network, craft and replica.blog placed on this box),
# told to the storage service's feed socket until it has them
box.succeed("mkdir -p /tmp/b && systemd-run --setenv=PATH=/run/current-system/sw/bin --unit issue -- commonty-privnet issue /run/commonty-feed/sock /tmp/b")
box.wait_until_succeeds("test -s /tmp/b/ids")
ids = dict(line.split() for line in box.succeed("cat /tmp/b/ids").strip().splitlines())
net = ids["alice-Member"]

box.succeed("ssh-keygen -q -t ed25519 -N '' -C dana@a -f /root/k")
key = box.succeed("cat /root/k.pub").strip()

with subtest("two computers start on alice's network through it"):
    order(dict(do="create", settings=settings(A, "a", "craft.alice"), user="dana", ssh_keys=[key]))
    order(dict(do="create", settings=settings(B, "b", "replica.blog.alice"), user="dana", ssh_keys=[key]))
    # the records may still be on their way: until they are, the box refuses
    # a node it does not know is placed here
    def started(cid):
        try:
            order(dict(do="start", id=cid))
            return True
        except BaseException:
            return False
    retry(lambda _: started(A), timeout_seconds=120)
    retry(lambda _: started(B), timeout_seconds=120)
    box.succeed(f"systemctl is-active commonty-computer-{A}.service commonty-computer-{B}.service")

with subtest("one reaches the other's SSH by its .internal name"):
    # the guest agent answers once the guest is up
    box.wait_until_succeeds(inside(62500, A, "true"), timeout=600)
    box.succeed(inside(62500, A, "cat > /tmp/k && chmod 600 /tmp/k", stdin="/root/k"))
    ssh = ("ssh -n -i /tmp/k -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null "
           "-o ConnectTimeout=10 dana@replica.blog.alice.internal whoami")
    try:
        box.wait_until_succeeds(inside(62500, A, ssh) + " | grep -qx dana", timeout=600)
    except BaseException:
        box.execute(inside(62500, A, "ip -br addr; resolvectl status; " + ssh.replace("ssh -n", "ssh -v -n")) + " >&2")
        box.execute("journalctl --no-pager -u commonty-storage -u commonty-compute | tail -60 >&2")
        raise

def now(node, user="root"):
    ask = shlex.quote(json.dumps(dict(node=node)))
    run = f"echo {ask} | commonty-compute-box now {CONF}"
    if user != "root":
        run = f"echo {ask} | systemd-run --pipe --quiet -p User={user} -p SupplementaryGroups=commonty-compute-now commonty-compute-box now {CONF}"
    try:
        return json.loads(box.succeed(run))
    except BaseException:
        # who should have answered, and where: now.sock is made only on a box
        # whose config names its group (now_gid)
        box.execute("systemctl status --no-pager commonty-compute.service >&2; "
                    f"jq '{{run, now_gid}}' {CONF} >&2; ls -la \"$(jq -r .run {CONF})\" >&2; "
                    "journalctl --no-pager -u commonty-compute | tail -30 >&2")
        raise

def cpu_settles(low, high, what):
    # measured over the last seconds: asked until those are of this load alone
    seen = []
    for _ in range(40):
        time.sleep(3)
        seen.append(now("craft.alice")["ok"]["cpu"])
        if seen[-1] is not None and low <= seen[-1] <= high:
            return seen[-1]
    raise AssertionError(f"{what}: the CPU was never from {low} to {high}: {seen}")

with subtest("what a computer is doing now, for the network service only"):
    box.wait_until_succeeds("journalctl -u commonty-storage -o cat | grep -q 'computers: what they do now through /run/commonty-compute/now.sock'", timeout=60)
    box.succeed("test \"$(stat -c %G:%a /run/commonty-compute/now.sock)\" = commonty-compute-now:660")
    box.fail(f"echo '{{\"node\":\"craft.alice\"}}' | runuser -u nobody -- commonty-compute-box now {CONF}")
    # the guest agent's filesystems may take a moment after it first answers
    for _ in range(60):
        v = now("craft.alice", user="commonty-storage")["ok"]
        if v.get("home"):
            break
        time.sleep(2)
    assert v["running"] and v["since"] > 0, v
    assert 0 <= v["cpu"] <= 1, v
    assert 0 < v["memory"]["used"] <= v["memory"]["total"] == GIB, v
    assert 0 < v["root"]["used"] < v["root"]["total"] <= 8 * GIB, v
    assert 0 <= v["home"]["used"] < v["home"]["total"] <= GIB, v
    events = [e["what"] for e in v["events"]]
    assert events[0] == "created" and events[-1] == "started", v
    assert "error" in now("nothing.alice"), "a node not on this box"

with subtest("purged from Trash, its disks and user are freed"):
    order(dict(do="delete", id=B))
    box.succeed(f"test -e /var/lib/commonty-compute/trash/{B}/home.qcow2")
    order(dict(do="purge", id=B))
    box.fail(f"test -e /var/lib/commonty-compute/trash/{B}")
    box.fail(f"test -e /var/lib/commonty-compute/keys/{B}")
    status = json.loads(box.succeed(f"echo '{{\"ask\":\"status\"}}' | commonty-compute-box order {CONF}"))
    assert [c["id"] for c in status["computers"]] == [A], status
    # its user is free for the next computer
    out = order(dict(do="create", settings=settings(B, "b", "replica.blog.alice"), user="dana", ssh_keys=[key]))
    assert out["uid"] == 62501, out

with subtest("its numbers are its own: idle, one core of two busy, both, and its memory"):
    # both of the box's cores are free: the other computer is not started
    order(dict(do="stop", id=A))
    order(dict(do="resize", settings=settings(A, "a", "craft.alice", cpu=2000)))
    order(dict(do="start", id=A))
    box.wait_until_succeeds(inside(62500, A, "true"), timeout=600)
    busy = "systemd-run --unit busy%d sh -c 'while :; do :; done'"
    print(f"idle: {cpu_settles(0.000001, 0.1, 'idle')}")
    box.succeed(inside(62500, A, busy % 1))
    print(f"one core of two: {cpu_settles(0.4, 0.65, 'one core busy')}")
    box.succeed(inside(62500, A, busy % 2))
    print(f"both cores: {cpu_settles(0.85, 1.0, 'both cores busy')}")
    box.succeed(inside(62500, A, "systemctl stop busy1 busy2"))
    cpu_settles(0.000001, 0.1, "idle again")
    # its memory as the computer says, never with the files it has read
    box.succeed(inside(62500, A, "sh -c 'dd if=/dev/zero of=/home/big bs=1M count=300 && cat /home/big >/dev/null'"))
    time.sleep(3)
    said = now("craft.alice")["ok"]
    free = dict(l.split(":") for l in box.succeed(inside(62500, A, "cat /proc/meminfo")).splitlines())
    used = sum(s * int(free[k].split()[0]) << 10 for k, s in (("MemTotal", 1), ("MemAvailable", -1)))
    assert said["memory"]["total"] == GIB and abs(said["memory"]["used"] - used) < 64 << 20, (said, used)
    # and all of it soon: the answer the page waits for
    t = time.time()
    said = now("craft.alice")["ok"]
    print(f"answered in {time.time() - t:.2f} s: {said}")
    assert None not in (said["cpu"], said["memory"]["used"], said["root"], said["home"]), said
    # its disks as the computer itself says
    for mount, part in (("/", "root"), ("/home", "home")):
        size = int(box.succeed(inside(62500, A, f"df -B1 --output=size {mount} | tail -1")))
        assert abs(said[part]["total"] - size) < size // 10, (part, said, size)

with subtest("a computer left running starts again once the network's socket comes up"):
    # a boot: the computer gone, the compute service up before the storage
    # service's attach socket (home3, 2026-12-13: one try, and it stayed off)
    box.succeed(f"systemctl stop commonty-computer-{A}.service commonty-storage.service commonty-compute.service")
    box.succeed("systemctl start commonty-compute.service")
    box.wait_until_succeeds(f"journalctl -u commonty-compute -o cat | grep -q 'computer {A}: .*private network.*(try 1 of'", timeout=60)
    box.fail(f"systemctl is-active commonty-computer-{A}.service")
    box.succeed("systemctl start commonty-storage.service")
    box.wait_until_succeeds(f"systemctl is-active commonty-computer-{A}.service", timeout=300)
    box.wait_until_succeeds(inside(62500, A, "true"), timeout=600)
    # its activity: the starts that waited for the network's socket, then
    # the one that worked
    events = [e["what"] for e in now("craft.alice")["ok"]["events"]]
    assert events[-1] == "started" and "failed" in events, events

with subtest("a new game server comes up, and its runner answers"):
    # room for it: the other computer has both of the box's cores
    order(dict(do="stop", id=A))
    order(dict(do="delete", id=B))
    order(dict(do="purge", id=B))
    order(dict(do="create", settings=settings(B, "b", "replica.blog.alice", os="games"), user="dana", ssh_keys=[key]))
    retry(lambda _: started(B), timeout_seconds=120)

    def game(**req):
        ask = shlex.quote(json.dumps(dict(node="replica.blog.alice", req=req)))
        return json.loads(box.succeed(f"echo {ask} | commonty-compute-box game {CONF}"))

    # until it answers: for how long nothing was heard, and what its system
    # printed; no settings were given, so then it waits for them
    end, silent, boot = time.monotonic() + 300, [], []
    while (a := game(do="status")).get("ok", {}).get("waiting") != "no settings yet":
        if "silent" in a.get("ok", {}):
            silent.append(a["ok"]["silent"])
            c = game(do="console", after=0).get("ok", {})
            boot = c["lines"] if c.get("boot") else boot
        if time.monotonic() > end:
            raise Exception(f"its runner does not answer: {a}\n" + "\n".join(str(line) for _, line in boot))
        time.sleep(1)
    assert silent and silent == sorted(silent) and boot, (silent, boot)
    assert a["ok"]["vm"] is True and a["ok"]["spec"] is False, a
    # its files are on the home disk, made at this first start, and its own
    box.succeed(inside(62501, B, "findmnt -n -o SOURCE,FSTYPE /home") + " | grep -Eq '^/dev/vdb +ext4'")
    box.succeed(inside(62501, B, "stat -c %U /home/container") + " | grep -qx container")
