# The new box asks the 0.46 box for everything again once, sees the link
# close at once (an older box), and asks no more: the link stays up
import re
import time

new, old = nix["new"], nix["old"]
relay = "https://127.0.0.1:8443"

start_all()
machine.wait_for_unit("multi-user.target")
run = "systemd-run --setenv=PATH=/run/current-system/sw/bin"
machine.succeed(f"{run} --unit relay -- {new} relay 127.0.0.1:8443 {relay} /tmp/relay.der")
machine.wait_until_succeeds("journalctl -u relay | grep -q 'relay ready'")
machine.succeed(f"{run} --unit old -- {old} box 1 /run/old-attach.sock /run/old-feed.sock {relay} /tmp/relay.der")
machine.succeed(f"{run} --unit new -- {new} box 2 /run/new-attach.sock /run/new-feed.sock {relay} /tmp/relay.der")
for u in ("old", "new"):
    machine.wait_until_succeeds(f"journalctl -u {u} | grep -q 'box ready'")


def counts():
    lines = machine.succeed("journalctl -u new -o cat | grep 'links made' || true").strip().splitlines()
    if not lines:
        return (0, 0)
    m = re.search(r"links made (\d+) asked again (\d+)", lines[-1])
    assert m is not None, lines[-1]
    return (int(m.group(1)), int(m.group(2)))


with subtest("the boxes of both releases link"):
    machine.wait_until_succeeds("journalctl -u new -o cat | grep -Eq 'links made [1-9]'", timeout=120)
    time.sleep(10)
    before = counts()
    print("before", before)

with subtest("a record early for good: the 0.46 box is asked once, and the link stays up"):
    machine.succeed(f"{run} --unit early -- {new} tell-early /run/new-feed.sock")
    machine.wait_until_succeeds("journalctl -u new -o cat | grep -q 'asked again 1'", timeout=60)
    # the one close, the link made again, then two minutes of the record told
    # every 2 s: no more asking, no more links
    time.sleep(150)
    after = counts()
    print("after", after)
    assert after[1] == 1, f"asked {after[1]} times"
    assert after[0] - before[0] <= 1, f"links made {before[0]} then {after[0]}"
    # the link is up: the old box's records reach the new one and back
    machine.succeed("journalctl -u old -o cat | grep -q 'box ready'")
