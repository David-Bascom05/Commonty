# Two boxes behind two NATs exchange pieces: directly after hole punching,
# through a box relay when punching is blocked, through the Cloudflare
# relay when no box relays (docs/design/transport.md). Every exchange is a
# 4 MB blob written and read back, its requests signed and its answers
# checked as on every route.
relay_url = "https://10.0.0.1:8443"
cf = "http://10.0.0.2:8787"

start_all()
for m in (relay, cloud, nat1, nat2, box1, box2):
    m.wait_for_unit("multi-user.target")

# the homes are cut off from each other but through the internet
box1.fail("ping -c1 -W1 192.168.2.2")
box1.succeed("ping -c1 -W2 10.0.0.1")

relay.succeed("systemd-run --unit nat-relay -- commonty-nat relay 0.0.0.0:8443 " + relay_url + " /tmp/relay.der 1 2")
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
    assert "path direct 10.0.0.20" in out, out
    assert frames() == 0, "a frame went through Cloudflare on a direct path"

with subtest("through the box relay when punching is blocked"):
    # UDP between the two homes' public addresses dropped on both routers
    for r, other in ((nat1, "10.0.0.20"), (nat2, "10.0.0.10")):
        r.succeed(
            "nft add table inet block && "
            "nft add chain inet block out '{ type filter hook postrouting priority 0 ; }' && "
            f"nft add rule inet block out ip daddr {other} meta l4proto udp drop"
        )
    out = fetch()
    print(out)
    assert "path relayed https://10.0.0.1:8443" in out, out
    assert frames() == 0, "a frame went through Cloudflare beside a box relay"

with subtest("through Cloudflare when no box relays"):
    relay.succeed("systemctl stop nat-relay")
    out = fetch()
    print(out)
    assert "path cloudflare" in out, out
    assert frames() >= 2
