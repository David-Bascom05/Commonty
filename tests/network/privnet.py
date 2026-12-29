# A member's private network across two homes (docs/design/compute.md,
# Networking): VM to VM across homes by .internal names, a Postgres standby
# replicating from its primary in the other home, alice's laptop through its
# OS interface and her tablet through the app's own stack, a guest reaching
# her game server and nothing else, a stranger refused, a revoked device and
# a member the users log drops cut off at once, and a database the
# controller takes off its box unreachable at once. No record is placed by hand:
# they reach box1 on its feed socket, box2 and every device over the feed.
import json
import shlex

relay_url = "https://20.0.0.1:8443"
attach = "/run/privnet.sock"
feed = "/run/privnet-feed.sock"

start_all()
for m in (outside, bob, guest, nat1, nat2, box1, box2):
    m.wait_for_unit("multi-user.target")

box1.fail("ping -c1 -W1 192.168.2.2")

outside.succeed(f"systemd-run --setenv=PATH=/run/current-system/sw/bin --unit relay -- commonty-privnet relay 0.0.0.0:8443 {relay_url} /tmp/relay.der")
outside.wait_until_succeeds("journalctl -u relay | grep -q 'relay ready'")
cert = outside.succeed("base64 -w0 /tmp/relay.der")

for m in (box1, box2, outside, bob, guest):
    m.succeed(f"echo {cert} | base64 -d > /tmp/relay.der")

for seed, b in (("1", box1), ("2", box2)):
    b.succeed(f"systemd-run --setenv=PATH=/run/current-system/sw/bin --unit privnet -- commonty-privnet box {seed} {attach} {feed} {relay_url} /tmp/relay.der")
    b.wait_until_succeeds("journalctl -u privnet | grep -q 'box ready'")

# the records' sources (the users Worker, alice's devices, the controller)
# tell box1, as the control agent does; box2 has them only over the feed
box1.succeed(f"mkdir -p /tmp/b && systemd-run --setenv=PATH=/run/current-system/sw/bin --unit issue -- commonty-privnet issue {feed} /tmp/b")
box1.wait_until_succeeds("test -s /tmp/b/ids")
ids = dict(line.split() for line in box1.succeed("cat /tmp/b/ids").strip().splitlines())
print(ids)
for b in (box1, box2):
    b.wait_until_succeeds("journalctl -u privnet -o cat | grep -q 'records log .* placements 4'", timeout=120)
box2.fail("test -e /tmp/b")


def vm(b, ns, net, node, tap="pn0"):
    b.succeed(f"ip netns list | grep -qw {ns} || ip netns add {ns}")
    b.succeed(f"systemd-run --setenv=PATH=/run/current-system/sw/bin --unit vm-{ns}-{tap} -- ip netns exec {ns} commonty-privnet vm {attach} {ids[net]} {node} {ns} {tap}")
    b.wait_until_succeeds(f"journalctl -u vm-{ns}-{tap} | grep -q 'vm ready'")
    line = b.succeed(f"journalctl -u vm-{ns}-{tap} | grep 'vm ready' | tail -1")
    return [w for w in line.split() if ":" in w and "/" in w][0].split("/")[0]


db = vm(box1, "vm-db", "alice-Member", "db.blog.alice")
ci = vm(box1, "vm-ci", "acme-Org", "ci.acme")
replica = vm(box2, "vm-replica", "alice-Member", "replica.blog.alice")
craft_member = vm(box2, "vm-craft", "alice-Member", "craft.alice")
craft = vm(box2, "vm-craft", "alice-Game", "craft.alice", "pn1")
print("db", db, "replica", replica, "craft", craft)

with subtest("a box attaches no VM the records do not place on it"):
    box2.succeed("ip netns add vm-x")
    box2.fail(f"ip netns exec vm-x commonty-privnet vm {attach} {ids['alice-Member']} db.blog.alice vm-x pn0")

with subtest(".internal names resolve on a VM, from the records"):
    out = box2.succeed("ip netns exec vm-replica dig +short AAAA db.blog.internal").strip()
    assert out == db, out
    out = box2.succeed("ip netns exec vm-replica dig +short AAAA db.blog.alice.internal").strip()
    assert out == db, out
    box2.succeed("ip netns exec vm-replica dig +short A db.blog.internal | grep -q '^100\\.'")
    out = box2.succeed("ip netns exec vm-replica dig AAAA nosuch.internal")
    assert "NXDOMAIN" in out, out

with subtest("VM to VM across homes"):
    box2.wait_until_succeeds(f"ip netns exec vm-replica ping -c1 -W3 {db}", timeout=90)
    box1.succeed(f"ip netns exec vm-db ping -c3 -W3 {replica}")
    # the VM's link reaches neither its box nor the box's LAN
    box1.fail("ip netns exec vm-db ping -c1 -W2 192.168.1.2")
    box1.fail("ip netns exec vm-db ping -c1 -W2 192.168.1.1")

with subtest("a Postgres standby replicates from its primary in the other home"):
    box1.succeed(
        "mkdir -p /var/lib/pg /tmp/pgdb && chown pg:pg /var/lib/pg /tmp/pgdb",
        "runuser -u pg -- pgx initdb -D /var/lib/pg/db --auth=trust >/dev/null",
        "echo \"listen_addresses='*'\" >> /var/lib/pg/db/postgresql.conf",
        "echo \"unix_socket_directories='/tmp/pgdb'\" >> /var/lib/pg/db/postgresql.conf",
        "echo 'host all all ::/0 trust' >> /var/lib/pg/db/pg_hba.conf",
        "echo 'host replication all ::/0 trust' >> /var/lib/pg/db/pg_hba.conf",
        "ip netns exec vm-db runuser -u pg -- pgx pg_ctl -D /var/lib/pg/db -l /var/lib/pg/db.log start",
        "runuser -u pg -- pgx psql -h /tmp/pgdb -d postgres -c 'create table t (x int); insert into t values (42)'",
    )
    box2.succeed(
        "mkdir -p /var/lib/pg /tmp/pgrep && chown pg:pg /var/lib/pg /tmp/pgrep",
        f"ip netns exec vm-replica runuser -u pg -- pgx pg_basebackup -h {db} -U pg -D /var/lib/pg/replica -R -X stream",
        "sed -i \"s|^unix_socket_directories.*|unix_socket_directories='/tmp/pgrep'|\" /var/lib/pg/replica/postgresql.conf",
        "ip netns exec vm-replica runuser -u pg -- pgx pg_ctl -D /var/lib/pg/replica -l /var/lib/pg/replica.log start",
    )
    box2.wait_until_succeeds("runuser -u pg -- pgx psql -h /tmp/pgrep -d postgres -tAc 'select x from t' | grep -qx 42")
    box1.succeed("runuser -u pg -- pgx psql -h /tmp/pgdb -d postgres -c 'insert into t values (43)'")
    box2.wait_until_succeeds("runuser -u pg -- pgx psql -h /tmp/pgrep -d postgres -tAc 'select count(*) from t' | grep -qx 2")
    out = box1.succeed("runuser -u pg -- pgx psql -h /tmp/pgdb -d postgres -tAc 'select client_addr from pg_stat_replication'")
    assert replica in out, out


def ever_connected(b, seed):
    out = b.succeed("journalctl -u privnet -o cat | grep -o '^connected \\[.*\\]' || true")
    return any(seed in line[len("connected ["):-1].split(",") for line in out.splitlines())


def device(m, seed, unit, extra=""):
    m.succeed(f"systemd-run --setenv=PATH=/run/current-system/sw/bin --unit {unit} -- commonty-privnet device {seed} {relay_url} /tmp/relay.der /tmp/{unit}.nets {extra}")
    m.wait_until_succeeds(f"journalctl -u {unit} | grep -q 'device ready'")
    nets = {}
    for line in m.succeed(f"cat /tmp/{unit}.nets").strip().splitlines():
        net, iface, v6, v4, dns = line.split()
        nets[net] = (iface, v6, v4, dns)
    return nets


with subtest("alice's laptop, through its OS interface"):
    laptop = device(outside, "21", "laptop")
    dns = laptop["alice-Member"][3]
    out = outside.succeed(f"dig +short AAAA db.blog.internal @{dns}").strip()
    assert out == db, out
    out = outside.succeed(f"dig AAAA mybox.internal @{dns}")
    assert "NXDOMAIN" in out, out
    outside.wait_until_succeeds(f"ping -c1 -W3 {db}", timeout=90)
    outside.succeed(f"pgx psql -h {db} -U pg -d postgres -tAc 'select count(*) from t' | grep -qx 2")
    outside.wait_until_succeeds(f"ping -c1 -W3 {replica}", timeout=60)

with subtest("alice's tablet, through the app's own stack, forwarding a port"):
    outside.succeed(f"systemd-run --setenv=PATH=/run/current-system/sw/bin --unit tablet -- commonty-privnet forward 25 {relay_url} /tmp/relay.der 127.0.0.1:15432 db.blog.internal 5432")
    outside.wait_until_succeeds("journalctl -u tablet | grep -q 'forward ready'")
    outside.wait_until_succeeds("pgx psql -h 127.0.0.1 -p 15432 -U pg -d postgres -tAc 'select count(*) from t' | grep -qx 2", timeout=90)

with subtest("a guest reaches the game server it was invited to, and nothing else"):
    box2.succeed("systemd-run --setenv=PATH=/run/current-system/sw/bin --unit craft -- ip netns exec vm-craft python3 -m http.server 25565 --bind ::")
    gus = device(guest, "23", "gus")
    assert list(gus) == ["alice-Game"], gus
    gdns = gus["alice-Game"][3]
    out = guest.succeed(f"dig +short AAAA craft.alice.internal @{gdns}").strip()
    assert out == craft, out
    # closed until the box is told which ports are open, as the games service
    # tells it (core/compute/box/src/attach.rs, `open`)
    guest.fail(f"curl -sf -g -m5 http://[{craft}]:25565/")
    told = json.dumps({"open": {"network": ids["alice-Game"], "node": "craft.alice", "ports": {"tcp": [25565], "udp": []}}})
    out = box2.succeed(
        "python3 -c 'import socket, sys; s = socket.socket(socket.AF_UNIX); "
        f"s.connect(\"{attach}\"); s.sendall(sys.argv[1].encode() + b\"\\n\"); print(s.recv(99).decode())' {shlex.quote(told)}"
    )
    assert json.loads(out) == {"open": True}, out
    box2.succeed("systemd-run --setenv=PATH=/run/current-system/sw/bin --unit rcon -- ip netns exec vm-craft python3 -m http.server 25575 --bind ::")
    guest.wait_until_succeeds(f"curl -sf -g -m5 http://[{craft}]:25565/ >/dev/null", timeout=90)
    # another port of the same server stays closed to a guest, and open to alice
    alices = laptop["alice-Game"][0]
    outside.wait_until_succeeds(f"curl -sf -g -m5 --interface {alices} http://[{craft}]:25575/ >/dev/null", timeout=60)
    guest.fail(f"curl -sf -g -m5 http://[{craft}]:25575/", f"ping -c2 -W2 {craft}")
    # nothing else has a name or a route for the guest
    out = guest.succeed(f"dig AAAA db.blog.internal @{gdns}")
    assert "NXDOMAIN" in out, out
    out = guest.succeed(f"dig AAAA laptop.alice.internal @{gdns}")
    assert "NXDOMAIN" in out, out
    guest.fail(f"ping -c1 -W2 {db}")
    alice_on_game = laptop["alice-Game"][1]
    guest.fail(f"ping -c2 -W2 {alice_on_game}")
    # the server's member address is not the guest's either
    guest.fail(f"curl -sf -g -m5 http://[{craft_member}]:25565/")

with subtest("a stranger who claims a place on alice's network is refused by the boxes"):
    stranger = device(guest, "24", "stranger", "claim")
    assert "alice-Member" in stranger, stranger
    guest.fail(f"ping -c3 -W3 {db}")
    guest.fail(f"ping -c3 -W3 {replica}")
    for b in (box1, box2):
        assert not ever_connected(b, "24")

with subtest("a member the users log drops is cut off at once"):
    bobs = device(bob, "22", "bob")
    adns = bobs["acme-Org"][3]
    out = bob.succeed(f"dig +short AAAA ci.internal @{adns}").strip()
    assert out == ci, out
    bob.wait_until_succeeds(f"ping -c1 -W3 {ci}", timeout=90)
    box1.wait_until_succeeds("journalctl -u privnet -o cat | grep '^connected \\[' | tail -1 | grep -qE '[[,]22[],]'")
    # bob is not on alice's own network
    bob.fail(f"ping -c1 -W2 {db}")
    box1.succeed("touch /tmp/b/remove")
    box1.wait_until_succeeds("journalctl -u privnet -o cat | grep '^connected \\[' | tail -1 | grep -vqE '[[,]22[],]'", timeout=10)
    bob.fail(f"ping -c3 -W2 {ci}")
    # alice is still on her organisation's network
    outside.wait_until_succeeds(f"ping -c1 -W3 {ci}", timeout=30)

with subtest("a device alice revokes is cut off at once, her other device stays"):
    outside.succeed("pgx psql -h 127.0.0.1 -p 15432 -U pg -d postgres -tAc 'select 1'")
    box1.succeed("touch /tmp/b/revoke")
    box1.wait_until_succeeds("journalctl -u privnet -o cat | grep '^connected \\[' | tail -1 | grep -vqE '[[,]25[],]'", timeout=10)
    box2.wait_until_succeeds("journalctl -u privnet -o cat | grep '^connected \\[' | tail -1 | grep -vqE '[[,]25[],]'", timeout=10)
    outside.fail("timeout 10 pgx psql -h 127.0.0.1 -p 15432 -U pg -d postgres -tAc 'select 1'")
    outside.succeed(f"ping -c1 -W3 {db}")

with subtest("a thing the controller takes off its box is cut off at once"):
    dns = laptop["alice-Member"][3]
    box1.succeed("touch /tmp/b/unplace")
    # the tombstone reaches box1 from its agent's answer, box2 and alice's
    # laptop over the feed
    box1.wait_until_succeeds("journalctl -u issue -o cat | grep -q 'unplaced db.blog'")
    outside.wait_until_succeeds(f"dig AAAA db.blog.internal @{dns} | grep -q NXDOMAIN", timeout=30)
    outside.fail(f"ping -c3 -W2 {db}")
    box2.fail(f"ip netns exec vm-replica ping -c2 -W2 {db}")
    # the rest of alice's network stays
    outside.succeed(f"ping -c1 -W3 {replica}")
