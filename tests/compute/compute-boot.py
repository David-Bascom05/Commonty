import json, shlex, time

ID = "0123456789abcdef"
CONF = "/etc/commonty-compute/config.json"
GIB = 1 << 30
seq = [0]

def envelope(o, seed=9):
    seq[0] += 1
    return box.succeed(f"echo {shlex.quote(json.dumps(o))} | sign-order {seq[0]} {seed}").strip()

def send(env):
    return f"echo {shlex.quote(env)} | commonty-compute-box order {CONF}"

def order(o):
    return json.loads(box.succeed(send(envelope(o))))

def refused(o, seed=9):
    box.fail(send(envelope(o, seed)))

def ssh(cmd):
    # from the owner's laptop, over her private network
    return ("timeout 120 ssh -n -i /root/k -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null "
            f"-o ConnectTimeout=10 -o ServerAliveInterval=5 -o ServerAliveCountMax=3 dana@{addr[0]} {shlex.quote(cmd)}")

addr = [None]

def settings(**kw):
    s = dict(id=ID, name="Dev box", os="nixos", cpuMillis=1000, memory=GIB, rootBytes=8 * GIB,
             homeBytes=GIB, where="any", nested=False, networks=NETS)
    s.update(kw)
    return s

def booted(timeout=600):
    # the guest's console, read as its user, kept for when it does not come up
    box.execute(f"systemd-run --uid=62500 --gid=62500 -E PATH=/run/current-system/sw/bin sh -c "
                f"'socat -u UNIX-CONNECT:/run/commonty-compute/{ID}/vm/console.sock - >> /tmp/console-62500.log'")
    try:
        internet.wait_until_succeeds(ssh("true"), timeout=timeout)
    except BaseException:
        box.execute("tail -c 6000 /tmp/console-62500.log >&2")
        box.execute("journalctl --no-pager -u privnet | tail -30 >&2")
        internet.execute(ssh("true").replace("ssh -n -i", "ssh -n -v -i") + " 2>&1 | tail -20 >&2")
        raise

def now():
    # what its owner's page is told (now.sock)
    said = json.loads(box.succeed("echo '{\"node\":\"craft.alice\"}' | socat -t 20 - UNIX-CONNECT:/run/commonty-compute/now.sock"))
    return said["ok"]

def cpu_settles(low, high, what):
    # each look measures since the one before: asked until a whole look is
    # of this load alone
    seen = []
    for _ in range(40):
        time.sleep(3)
        seen.append(now()["cpu"])
        if seen[-1] is not None and low <= seen[-1] <= high:
            return seen[-1]
    raise AssertionError(f"{what}: the CPU was never from {low} to {high}: {seen}")

start_all()
for m in (lan, internet):
    m.wait_for_unit("web80.service")
    m.wait_for_open_port(80)
internet.wait_for_open_port(25)
internet.wait_for_open_port(3333)
box.wait_for_unit("commonty-compute.service")
box.wait_for_open_port(8080)

# the private network: a relay on the internet, the box's network service and
# its attach socket, the records (alice's network, craft placed on this box),
# and alice's laptop
relay_url = "https://1.2.3.4:8443"
internet.succeed(f"systemd-run --setenv=PATH=/run/current-system/sw/bin --unit relay -- commonty-privnet relay 0.0.0.0:8443 {relay_url} /tmp/relay.der")
internet.wait_until_succeeds("journalctl -u relay | grep -q 'relay ready'")
cert = internet.succeed("base64 -w0 /tmp/relay.der")
box.succeed(f"echo {cert} | base64 -d > /tmp/relay.der")
box.succeed(f"systemd-run --setenv=PATH=/run/current-system/sw/bin --unit privnet -- commonty-privnet box 2 /run/privnet.sock /run/privnet-feed.sock {relay_url} /tmp/relay.der")
box.wait_until_succeeds("journalctl -u privnet | grep -q 'box ready'")
box.succeed("mkdir -p /tmp/b && systemd-run --setenv=PATH=/run/current-system/sw/bin --unit issue -- commonty-privnet issue /run/privnet-feed.sock /tmp/b")
box.wait_until_succeeds("test -s /tmp/b/ids")
ids = dict(line.split() for line in box.succeed("cat /tmp/b/ids").strip().splitlines())
box.wait_until_succeeds("journalctl -u privnet -o cat | grep -q 'records log .* placements'", timeout=120)
NETS = [dict(network=ids["alice-Member"], node="craft.alice")]
internet.succeed(f"systemd-run --setenv=PATH=/run/current-system/sw/bin --unit laptop -- commonty-privnet device 21 {relay_url} /tmp/relay.der /tmp/laptop.nets")
internet.wait_until_succeeds("journalctl -u laptop | grep -q 'device ready'")
dns = [l.split() for l in internet.succeed("cat /tmp/laptop.nets").strip().splitlines() if l.startswith("alice-Member")][0][4]

box.succeed("ssh-keygen -q -t ed25519 -N '' -C dana@laptop -f /root/k")
key = box.succeed("cat /root/k.pub").strip()
k = box.succeed("base64 -w0 /root/k")
internet.succeed(f"echo {k} | base64 -d > /root/k && chmod 600 /root/k")

with subtest("only the controller's orders, each once"):
    refused(dict(do="create", settings=settings(), user="dana", ssh_keys=[key]), seed=8)
    refused(dict(do="create", settings=settings(), user="root", ssh_keys=[key]))
    first = envelope(dict(do="create", settings=settings(), user="dana", ssh_keys=[key]))
    box.succeed(send(first))
    box.fail(send(first))

with subtest("it starts as its own user, on its owner's private network"):
    try:
        order(dict(do="start", id=ID))
    except BaseException:
        box.execute(f"journalctl --no-pager -u commonty-compute -u commonty-computer-{ID} -u privnet | tail -60 >&2")
        raise
    box.succeed(f"systemctl is-active commonty-computer-{ID}.service")
    box.succeed(f"test \"$(systemctl show -P User commonty-computer-{ID}.service)\" = 62500")
    box.succeed(f"test \"$(ps -o uid= -p $(systemctl show -P MainPID commonty-computer-{ID}.service) | tr -d ' ')\" = 62500")
    # its name on alice's network, from her laptop
    internet.wait_until_succeeds(f"dig +short AAAA craft.alice.internal @{dns} | grep -q :", timeout=60)
    # its address on alice's network (the /48 her network's DNS is in)
    net48 = ":".join(dns.split(":")[:3]) + ":"
    addr[0] = [a for a in internet.succeed(f"dig +short AAAA craft.alice.internal @{dns}").split() if a.startswith(net48)][0]
    box.succeed(f"test \"$(stat -c %u /var/lib/commonty-compute/computers/{ID}/root.qcow2)\" = 62500")
    box.succeed(f"qemu-img info -U /var/lib/commonty-compute/computers/{ID}/root.qcow2 | grep -q 'encrypted: yes'")
    booted()

with subtest("the seed: the owner's login, /home on its own disk, public DNS"):
    internet.succeed(ssh("test \"$(whoami)\" = dana && test \"$HOME\" = /home/dana"))
    internet.succeed(ssh("test \"$(findmnt -n -o SOURCE /home)\" = /dev/vdb"))
    internet.succeed(ssh("sudo -n true"))
    internet.wait_until_succeeds(ssh("resolvectl dns | grep -q 1.1.1.1"), timeout=60)
    internet.fail(ssh("resolvectl dns | grep -q 10.0.2.3"))
    internet.succeed(ssh("systemctl is-active qemu-guest-agent"))

with subtest("from inside: the internet, and nothing of the box or its home"):
    def curl(url):
        return ssh(f"curl -sS --max-time 5 -o /dev/null {url}")
    internet.succeed(curl("http://1.2.3.4/"))
    for url in ("http://10.0.2.2:8080/", "http://81.2.0.5:8080/", "http://44.10.0.5:8080/",
                "http://44.10.0.7/", "http://1.2.3.4:25/", "http://1.2.3.4:3333/"):
        internet.fail(curl(url))
    internet.succeed(curl("http://1.2.3.4/"))

with subtest("save now quiesces through the guest agent"):
    assert order(dict(do="save-now", id=ID))["save"] == 1
    internet.succeed(ssh("echo kept > /home/dana/keep && sudo touch /etc/rebuild-marker && sync"))

with subtest("the computer's user can plant nothing root opens"):
    as_vm = "setpriv --reuid=62500 --regid=62500 --clear-groups "
    run = f"/run/commonty-compute/{ID}"
    box.fail(as_vm + f"ln -s /etc/shadow {run}/planted")
    box.fail(as_vm + f"touch /var/lib/commonty-compute/computers/{ID}/planted")
    box.succeed(f"test \"$(stat -c %u {run})\" = 0 && test \"$(stat -c %u {run}/vm)\" = 62500")
    # its own socket swapped for a link to the box's orders: refused, never followed as root
    box.succeed(as_vm + f"sh -c 'rm {run}/vm/agent.sock && ln -s /run/commonty-compute/orders.sock {run}/vm/agent.sock'")
    refused(dict(do="save-now", id=ID))
    box.succeed("systemctl is-active commonty-compute.service")

with subtest("the service restarts without the computer noticing"):
    box.succeed("systemctl restart commonty-compute.service")
    box.wait_for_unit("commonty-compute.service")
    internet.succeed(ssh("test -e /etc/rebuild-marker"))

with subtest("rebuild keeps /home, nothing else"):
    order(dict(do="rebuild", id=ID))
    booted()
    internet.succeed(ssh("test \"$(cat /home/dana/keep)\" = kept"))
    internet.fail(ssh("test -e /etc/rebuild-marker"))

with subtest("stop wipes its key and sockets; disks only grow"):
    order(dict(do="stop", id=ID))
    box.fail(f"systemctl is-active commonty-computer-{ID}.service")
    box.fail(f"test -e /run/commonty-compute/{ID}")
    order(dict(do="resize", settings=settings(homeBytes=2 * GIB, rootBytes=10 * GIB)))
    refused(dict(do="resize", settings=settings(homeBytes=GIB, rootBytes=10 * GIB)))
    refused(dict(do="resize", settings=settings(homeBytes=2 * GIB, rootBytes=10 * GIB, os="debian")))
    order(dict(do="start", id=ID))
    booted()
    internet.succeed(ssh("test \"$(lsblk -bndo SIZE /dev/vdb)\" = %d" % (2 * GIB)))
    internet.wait_until_succeeds(ssh("test \"$(df -B1 --output=size /home | tail -1)\" -gt %d" % (GIB * 3 // 2)), timeout=60)
    internet.succeed(ssh("test \"$(cat /home/dana/keep)\" = kept"))

with subtest("its numbers are its own: idle, one core of two busy, both, and its memory"):
    order(dict(do="stop", id=ID))
    order(dict(do="resize", settings=settings(homeBytes=2 * GIB, rootBytes=10 * GIB, cpuMillis=2000)))
    order(dict(do="start", id=ID))
    booted()
    idle = cpu_settles(0.000001, 0.1, "idle")
    print(f"idle: {idle}")
    internet.succeed(ssh("sudo systemd-run --unit busy1 sh -c 'while :; do :; done'"))
    print(f"one core of two: {cpu_settles(0.4, 0.65, 'one core busy')}")
    internet.succeed(ssh("sudo systemd-run --unit busy2 sh -c 'while :; do :; done'"))
    print(f"both cores: {cpu_settles(0.85, 1.0, 'both cores busy')}")
    internet.succeed(ssh("sudo systemctl stop busy1 busy2"))
    cpu_settles(0.000001, 0.1, "idle again")
    # its memory without the box's page cache of its disks
    said = now()
    assert 0 < said["memory"]["used"] < said["memory"]["total"], said
    unit = f"/sys/fs/cgroup$(systemctl show -P ControlGroup commonty-computer-{ID}.service)"
    anon = int(box.succeed(f"awk '$1 == \"anon\" {{ print $2 }}' {unit}/memory.stat"))
    assert abs(said["memory"]["used"] - min(anon, GIB)) < 64 << 20, (said, anon)
    # its disks as the computer itself says
    for mount, part in (("/", "root"), ("/home", "home")):
        size = int(internet.succeed(ssh(f"df -B1 --output=size {mount} | tail -1")))
        assert abs(said[part]["total"] - size) < size // 10, (part, said, size)

with subtest("a node the records do not place on this box gets no NIC"):
    stray = "0011223344556677"
    order(dict(do="create", settings=settings(id=stray, name="stray", networks=[dict(network=ids["alice-Member"], node="db.blog.alice")]), user="dana", ssh_keys=[key]))
    order(dict(do="stop", id=ID))
    refused(dict(do="start", id=stray))
    box.fail(f"systemctl is-active commonty-computer-{stray}.service")
    order(dict(do="delete", id=stray))
    order(dict(do="purge", id=stray))
    order(dict(do="start", id=ID))
    booted()

with subtest("a second computer gets its own user"):
    two = "fedcba9876543210"
    order(dict(do="create", settings=settings(id=two, name="two"), user="dana", ssh_keys=[key]))
    status = json.loads(box.succeed(f"echo '{{\"ask\":\"status\"}}' | commonty-compute-box order {CONF}"))
    assert sorted(c["uid"] for c in status["computers"]) == [62500, 62501], status
    refused(dict(do="start", id=two))  # the box has no room for both

with subtest("delete goes to Trash, and back"):
    order(dict(do="delete", id=ID))
    box.fail(f"systemctl is-active commonty-computer-{ID}.service")
    box.succeed(f"test -e /var/lib/commonty-compute/trash/{ID}/home.qcow2")
    refused(dict(do="start", id=ID))
    order(dict(do="restore", id=ID))
    order(dict(do="start", id=ID))
    booted()
    internet.succeed(ssh("test \"$(cat /home/dana/keep)\" = kept"))
    order(dict(do="delete", id=two))
    order(dict(do="purge", id=two))
    box.fail(f"test -e /var/lib/commonty-compute/trash/{two}")
