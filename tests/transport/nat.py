# Two boxes behind two NATs exchange pieces: directly after hole punching,
# through a box relay when punching is blocked, through the Cloudflare
# relay when no box relays (docs/design/transport.md). Every exchange is a
# 4 MB blob written and read back, its requests signed and its answers
# checked as on every route. Then box1, its router mapping its ports, is
# checked from box2's home and becomes a relay: its address discovery tells
# box2 its NAT's address, pieces go through it when punching is blocked, a
# stranger is not served, a guest is while it is on a server, and a member's device is
# closed when the users log drops the member. With punching blocked, the
# live change feed is timed across both NATs through the box relay.
relay_url = "https://20.0.0.1:8443"
cf = "http://20.0.0.2:8787"

start_all()
for m in (relay, cloud, nat1, nat2, box1, box2):
    m.wait_for_unit("multi-user.target")

# the homes are cut off from each other but through the internet
box1.fail("ping -c1 -W1 192.168.2.2")
box1.succeed("ping -c1 -W2 20.0.0.1")

relay.succeed("systemd-run --unit nat-relay -- commonty-nat relay 0.0.0.0:8443 " + relay_url + " /tmp/relay.der 1 2 owner")
relay.wait_until_succeeds("journalctl -u nat-relay | grep -q 'relay ready'")
cert = relay.succeed("base64 -w0 /tmp/relay.der")
cloud.succeed("systemd-run --unit nat-cf -- commonty-nat cf 0.0.0.0:8787")
cloud.wait_until_succeeds("journalctl -u nat-cf | grep -q 'cf ready'")
for b in (box1, box2):
    b.succeed(f"echo {cert} | base64 -d > /tmp/relay.der")


def frames():
    return int(box1.succeed(f"curl -s {cf}/count").strip() or "0")


box2.succeed(f"systemd-run --unit nat-box -- commonty-nat box 2 1 {relay_url} /tmp/relay.der {cf} /tmp/addr")
box2.wait_until_succeeds("journalctl -u nat-box | grep -q 'ready at'")
addr = box2.succeed("cat /tmp/addr").strip()
box1.succeed(f"echo '{addr}' > /tmp/addr")


def fetch():
    # RUST_LOG=iroh=debug,noq_proto=debug says how the paths went
    return box1.succeed(f"commonty-nat fetch 1 2 /tmp/addr {relay_url} /tmp/relay.der {cf} 2>&1")


with subtest("directly, after punching through both NATs"):
    out = fetch()
    print(out)
    assert "path direct 20.0.0.20" in out, out
    assert frames() == 0, "a frame went through Cloudflare on a direct path"

with subtest("through the box relay when punching is blocked"):
    # UDP between the two homes' public addresses dropped on both routers
    for r, other in ((nat1, "20.0.0.20"), (nat2, "20.0.0.10")):
        r.succeed(
            "nft add table inet block && "
            "nft add chain inet block out '{ type filter hook postrouting priority 0 ; }' && "
            f"nft add rule inet block out ip daddr {other} meta l4proto udp drop"
        )
    out = fetch()
    print(out)
    assert "path relayed https://20.0.0.1:8443" in out, out
    assert frames() == 0, "a frame went through Cloudflare beside a box relay"

with subtest("the live change feed across both NATs, through the box relay"):
    # box2 keeps the owner's space; on box1, the owner's device follows it
    # there and writes: each write's signal, timed from the write's start
    # (docs/design/feed.md, What it must show: under two seconds across homes)
    out = box1.succeed(f"commonty-nat feed 2 /tmp/addr {relay_url} /tmp/relay.der {cf} 10 2>&1")
    print(out)
    assert "feed path relayed https://20.0.0.1:8443" in out, out
    worst = int(out.split("feed median ")[1].split(" worst ")[1].split(" ms")[0])
    assert worst < 2000, f"a signal took {worst} ms"
    assert frames() == 0, "a frame went through Cloudflare beside a box relay"

with subtest("through Cloudflare when no box relays"):
    relay.succeed("systemctl stop nat-relay")
    out = fetch()
    print(out)
    assert "path cloudflare" in out, out
    assert frames() >= 2


with subtest("box1's router maps its relay's ports; box2, of another home, checks it from outside"):
    for r in (nat1, nat2):
        r.succeed("nft delete table inet block")
    box1.succeed("commonty-nat owner > /tmp/members && mkdir -p /tmp/rb")
    box1.succeed(f"systemd-run --unit nat-relaybox -- commonty-nat relaybox 1 2 {cf} /tmp/members /tmp/rb")
    # before the router answers, the relay's own ports are offered; this is about the mapped ones
    box1.wait_until_succeeds("journalctl -u nat-relaybox | grep -q 'relay offered https://20.0.0.10:.* mapped$'", timeout=180)
    spec = box1.succeed("cat /tmp/rb/spec").strip()
    addr1 = box1.succeed("cat /tmp/rb/addr").strip()
    print("offered", spec)
    for m in (box2, cloud):
        m.succeed(f"echo '{spec}' > /tmp/spec")
    box2.succeed(f"echo '{addr1}' > /tmp/addr1")
    out = box2.succeed("commonty-nat check 2 1 /tmp/spec 2>&1")
    print(out)
    assert "checked: 1 reachable" in out, out
    # the relay box's address discovery: box2 learns the address its NAT gives it
    assert "qad 20.0.0.20:" in out, out
    box1.wait_until_succeeds("journalctl -u nat-relaybox | grep -q 'relay passed https://20.0.0.10:'", timeout=60)

with subtest("through the relay box when punching is blocked"):
    for r, other in ((nat1, "20.0.0.20"), (nat2, "20.0.0.10")):
        r.succeed(
            "nft add table inet block && "
            "nft add chain inet block out '{ type filter hook postrouting priority 0 ; }' && "
            f"nft add rule inet block out ip daddr {other} meta l4proto udp drop"
        )
    before = frames()
    out = box2.succeed(f"commonty-nat fetchp 2 1 /tmp/addr1 /tmp/spec {cf} 2>&1")
    print(out)
    assert "path relayed https://20.0.0.10" in out, out
    assert frames() == before, "a frame went through Cloudflare beside the relay box"

with subtest("a stranger is not served; a guest is, while it is on a server"):
    out = cloud.succeed("commonty-nat stranger /tmp/spec 2>&1")
    assert "stranger refused" in out, out
    out = cloud.succeed("commonty-nat guest /tmp/spec once 2>&1")
    assert "online true" not in out, out
    box1.succeed("commonty-nat guests > /tmp/rb/guests")
    out = cloud.succeed("commonty-nat guest /tmp/spec once 2>&1")
    print(out)
    assert "online true" in out.split("bare")[0], out
    assert "bare guest online false" in out, out
    # taken off its last server: its open connection ends, and it is not let in again
    cloud.succeed("systemd-run --unit nat-guest -- commonty-nat guest /tmp/spec")
    cloud.wait_until_succeeds("journalctl -u nat-guest | grep -q 'online true'", timeout=60)
    key = cloud.succeed("journalctl -u nat-guest -o cat | grep online").split()[1]
    box1.succeed(": > /tmp/rb/guests")
    box1.wait_until_succeeds(f"journalctl -u nat-relaybox | grep -q 'relay: kicked {key}'", timeout=60)
    cloud.succeed("systemctl stop nat-guest")
    out = cloud.succeed("commonty-nat guest /tmp/spec once 2>&1")
    assert "online true" not in out, out

with subtest("a member's device is served until the users log drops its member"):
    cloud.succeed("systemd-run --unit nat-member -- commonty-nat member /tmp/spec")
    cloud.wait_until_succeeds("journalctl -u nat-member | grep -q 'online true'", timeout=60)
    box1.succeed(": > /tmp/members")
    key = cloud.succeed("journalctl -u nat-member -o cat | grep online").split()[1]
    box1.wait_until_succeeds(f"journalctl -u nat-relaybox | grep -q 'relay: kicked {key}'", timeout=60)
    out = cloud.succeed("commonty-nat member /tmp/spec once 2>&1")
    assert "online false" in out, out
