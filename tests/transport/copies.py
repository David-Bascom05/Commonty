# Copies across homes (docs/design/addresses.md, Tests): two NAT homes, no
# Worker and no controller anywhere. The boxes' homes come out of what they
# see of each other; the site's two copies land in different homes; a site
# keeps serving through any front door while one copy's box is stopped; and
# the copies keep beating box to box with the Cloudflare relay blocked, its
# stand-in carrying no frame at any point.
import json

relay_url = "https://20.0.0.1:8443"
cf = "http://20.0.0.2:8787"
boxes = {1: box1, 2: box2, 3: box3, 4: box4}
home = {1: 1, 2: 1, 3: 2, 4: 2}

start_all()
for m in (relay, cloud, nat1, nat2, *boxes.values()):
    m.wait_for_unit("multi-user.target")
box1.fail("ping -c1 -W1 192.168.2.2")

relay.succeed("systemd-run --unit nat-relay -- commonty-nat relay 0.0.0.0:8443 " + relay_url + " /tmp/relay.der 1 2 3 4")
relay.wait_until_succeeds("journalctl -u nat-relay | grep -q 'relay ready'")
cert = relay.succeed("base64 -w0 /tmp/relay.der")
cloud.succeed("systemd-run --unit nat-cf -- commonty-nat cf 0.0.0.0:8787")
cloud.wait_until_succeeds("journalctl -u nat-cf | grep -q 'cf ready'")


def frames():
    return int(box1.succeed(f"curl -s {cf}/count").strip() or "0")


for n, b in boxes.items():
    b.succeed(f"echo {cert} | base64 -d > /tmp/relay.der && mkdir -p /tmp/c")
    b.succeed(f"systemd-run --unit copies -- commonty-nat copies {n} 1,2,3,4 {relay_url} /tmp/relay.der /tmp/c")
    b.wait_until_succeeds("journalctl -u copies | grep -q 'copies box.* ready'", timeout=60)


def carry():
    # the books, box to box, as the boxes' reach book pulls carry them
    books = []
    for b in boxes.values():
        out = b.succeed("cat /tmp/c/book.json 2>/dev/null || echo '{}'")
        books.append(json.loads(out))
    text = json.dumps({"books": books})
    for b in boxes.values():
        b.succeed(f"cat > /tmp/c/in.json.new <<'JSON'\n{text}\nJSON\nmv /tmp/c/in.json.new /tmp/c/in.json")


def status(n):
    return json.loads(boxes[n].succeed("cat /tmp/c/copies-status.json"))


def placed(n):
    st = status(n)
    site = [f for f in st["placement"]["fleet"] if f["name"] == "site"]
    return site[0]["copies"] if site else []


keys = {}
for n, b in boxes.items():
    st = json.loads(b.wait_until_succeeds("cat /tmp/c/copies-status.json", timeout=60))
    keys[st["box"]] = n


def homes_of(copies):
    return sorted(home[keys[k]] for k in copies)


with subtest("homes come from what the boxes see, and the copies land in different homes"):
    agreed = None
    for _ in range(40):
        carry()
        views = [tuple(placed(n)) for n in boxes]
        if len(set(views)) == 1 and len(views[0]) == 2 and homes_of(views[0]) == [1, 2]:
            agreed = views[0]
            break
        box1.sleep(3)
    assert agreed, f"the boxes did not agree on copies in two homes: {views}"
    print("copies on", [keys[k] for k in agreed])
    holders = [keys[k] for k in agreed]
    # each holder runs the site, the others do not
    for n, b in boxes.items():
        runs = json.loads(b.succeed("cat /tmp/c/runs.json"))
        assert ("site" in runs) == (n in holders), (n, runs, holders)
    # nothing went through the Cloudflare stand-in
    assert frames() == 0

with subtest("the copies beat box to box"):
    for n in holders:
        boxes[n].wait_until_succeeds(
            "jq -e '.services[] | select(.service == \"site\") | .live | length == 2' /tmp/c/copies-status.json",
            timeout=90,
        )
    print(status(holders[0]))
    assert frames() == 0

with subtest("every box is a front door for the site"):
    for n, b in boxes.items():
        out = b.succeed("curl -sf -H 'Host: name--ann.commonty.org' http://127.0.0.1:7495/")
        served = int(out.strip().split("box")[1])
        assert served in holders, (n, out)
    assert frames() == 0, "a front door forwarded through Cloudflare"

with subtest("with the Cloudflare relay blocked and punching blocked, copies beat through the box relay"):
    for r, other in ((nat1, "20.0.0.20"), (nat2, "20.0.0.10")):
        r.succeed(
            "nft add table inet block && "
            "nft add chain inet block out '{ type filter hook postrouting priority 0 ; }' && "
            "nft add rule inet block out ip daddr 20.0.0.2 drop && "
            f"nft add rule inet block out ip daddr {other} meta l4proto udp drop"
        )
    box1.fail(f"curl -s -m 3 {cf}/count")
    # the beats find the relayed path; both copies stay live
    for n in holders:
        boxes[n].wait_until_succeeds(
            "jq -e '[.services[] | select(.service == \"site\") | .live[] | select(.path == \"relayed\")] | length >= 1' /tmp/c/copies-status.json",
            timeout=120,
        )
    print(status(holders[1]))

with subtest("a site keeps serving while one copy's box is stopped"):
    front = next(n for n in boxes if n not in holders)
    stopped, other = holders
    boxes[stopped].succeed("systemctl stop copies")
    out = boxes[front].wait_until_succeeds(
        f"curl -sf -m 30 -H 'Host: name--ann.commonty.org' http://127.0.0.1:7495/ | grep 'box{other}'", timeout=90
    )
    print(out)
    # the other copy takes over as primary once it hears nothing
    boxes[other].wait_until_succeeds(
        "jq -e --arg me \"$(jq -r .box /tmp/c/copies-status.json)\" '.services[] | select(.service == \"site\") | .primary == $me' /tmp/c/copies-status.json",
        timeout=90,
    )
    for r in (nat1, nat2):
        r.succeed("nft delete table inet block")
    assert frames() == 0, "a frame went through the Cloudflare stand-in"
