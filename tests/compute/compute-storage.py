import json, shlex, time

A, B = "0123456789abcdef", "fedcba9876543210"
CONF = "/etc/commonty-compute/config.json"
GIB = 1 << 30
seq = [0]

def order(o):
    seq[0] += 1
    env = box.succeed(f"echo {shlex.quote(json.dumps(o))} | sign-order {seq[0]}").strip()
    return json.loads(box.succeed(f"echo {shlex.quote(env)} | commonty-compute-box order {CONF}"))

def settings(cid, name, node):
    return dict(id=cid, name=name, os="nixos", cpuMillis=1000, memory=GIB, rootBytes=8 * GIB,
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

def now(node, user="root", **more):
    ask = shlex.quote(json.dumps(dict(node=node, **more)))
    run = f"echo {ask} | commonty-compute-box now {CONF}"
    if user != "root":
        run = f"echo {ask} | systemd-run --pipe --quiet -p User={user} -p SupplementaryGroups=commonty-compute-now commonty-compute-box now {CONF}"
    return json.loads(box.succeed(run))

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

with subtest("stop when idle sees a login, and nothing when there is none"):
    other = "replica.blog.alice"
    assert now(other)["ok"]["stopAfter"] == 0
    assert "error" in now(other, stopAfter=1)
    # long enough that nothing here stops it: what the looks say is the test
    assert now(other, stopAfter=10080)["ok"]["stopAfter"] == 10080
    def stays(want):
        def look(_):
            said = now(other)["ok"]["staysOn"]
            print("stays on:", said)
            return said == want
        return look
    # a look a minute; its boot's work and jobs end by themselves
    retry(stays([]), timeout_seconds=900)
    login = ssh.replace(" whoami", " sleep 3000")
    box.succeed(inside(62500, A, f"nohup {login} > /dev/null 2>&1 &"))
    retry(stays(["signed-in"]), timeout_seconds=240)
    box.succeed(inside(62500, A, "pkill -x ssh"))
    retry(stays([]), timeout_seconds=300)

with subtest("shut down from inside it is stopped, told, and starts again"):
    box.execute(inside(62500, A, ssh.replace(" whoami", " sudo systemctl poweroff")))
    box.wait_until_succeeds(f"grep -q {B} /run/commonty-compute/stopped.json", timeout=300)
    v = now(other)["ok"]
    assert not v["running"] and not v["wanted"] and v["events"][-1]["what"] == "stopped-itself", v
    order(dict(do="start", id=B))
    box.succeed(f"systemctl is-active commonty-computer-{B}.service")
    box.fail(f"grep -q {B} /run/commonty-compute/stopped.json")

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
