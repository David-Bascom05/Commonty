import shlex

start_all()
box.wait_for_unit("multi-user.target")
box.succeed("test -c /dev/kvm")
box.wait_for_unit("commonty-ci-transport.service")
# a simple service is active once started, before Python listens, and an
# address is set by its own unit: wait for both, never for the unit alone
for m, ports in ((internet, (80, 443, 25, 3333, 9418)), (lan, (80,)), (box, (8080,))):
    m.wait_for_unit("network-addresses-eth1.service")
    for port in ports:
        m.wait_for_open_port(port)
internet.wait_for_unit("dns.service")
# the box itself reaches everything: only the job's sockets are held back
for url in ("1.2.3.4", "1.2.3.4:25", "1.2.3.4:3333", "192.168.1.7", "44.10.0.7"):
    box.wait_until_succeeds(f"curl -sS --max-time 5 -o /dev/null http://{url}/", timeout=60)
box.succeed("mkdir -p /tmp/owner /tmp/source/.commonty/workflows")
# The job waits for its network (DHCP from the engine's stack), reaches the
# internet's web, git and DNS, and nothing of the box: its own addresses, its
# LAN whatever addresses that has, the engine's gateway or the cloud metadata
# address; and no mail or mining port anywhere
probe = "python3 -c 'import sys, urllib.request; urllib.request.urlopen(sys.argv[1], timeout=5)'"
ask = ("python3 -c 'import socket; s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.settimeout(5); "
       "s.sendto(bytes.fromhex(\"000101000001000000000000076578616d706c650000010001\"), (\"1.2.3.4\", 53)); assert s.recv(512)[-4:] == bytes([1, 2, 3, 4])'")
refused = ["81.2.0.5:8080", "44.10.0.5:8080", "192.168.1.5:8080", "192.168.1.7", "44.10.0.7", "10.0.2.2:8080",
           "169.254.169.254", "1.2.3.4:25", "1.2.3.4:3333"]
steps = f"""for i in $(seq 60); do {probe} http://1.2.3.4/ && break; sleep 1; done
{probe} http://1.2.3.4/ || exit 1
{probe} http://1.2.3.4:443/ || exit 1
git ls-remote git://1.2.3.4/repo main | grep -q refs/heads/main || exit 1
{ask} || exit 1
""" + "".join(f"{probe} http://{a}/job && echo reached {a} && exit 1 || true\n" for a in refused) + """\
printf 'actual isolated job\\n' > artifact.txt"""
workflow = "name: egress\non: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n" + "".join(
    "          " + line + "\n" for line in steps.splitlines()
) + ("      - uses: actions/upload-artifact@0000000000000000000000000000000000000000\n"
     "        with:\n          name: proof\n          path: artifact.txt\n")
box.succeed("printf %s " + shlex.quote(workflow) + " > /tmp/source/.commonty/workflows/check.yml")
box.succeed("git -C /tmp/source init -b main && git -C /tmp/source -c user.name=fixture -c user.email=fixture@example.invalid add . "
            "&& git -C /tmp/source -c user.name=fixture -c user.email=fixture@example.invalid commit -m fixture")
image_hash = box.succeed("cat " + nix["imageHashFile"]).strip()
# `prepare` starts the job once all of it is there: refused while the rules
# aren't loaded (they failed at boot), and started from what it staged once
# the box has loaded them, by itself
with subtest("no job before the rules hold"):
    box.wait_until_succeeds("journalctl --no-pager -u commonty-ci-firewall | grep -F 'Failed to start'", timeout=60)
    box.fail("nft list table inet commonty-ci")
    said = box.fail(f"COMMONTY_CI_FIXTURE_NETWORK=Outbound COMMONTY_CI_FIXTURE_TIMEOUT=300 commonty-ci-fixture prepare /tmp/owner /tmp/source {image_hash} 2>&1")
    assert "failed to launch installed CI attempt service" in said, said
    box.fail("journalctl --no-pager | grep -F 'attempt-disk-create'")
with subtest("the rules load by themselves after a failure at boot"):
    # several tries, and none given up
    box.wait_until_succeeds("test $(systemctl show -P NRestarts commonty-ci-firewall) -ge 3", timeout=60)
    box.fail("test -e /run/commonty-ci/egress")
    box.succeed("touch /run/rules-may-load")
    box.wait_until_succeeds("test -e /run/commonty-ci/egress", timeout=30)
    box.wait_until_succeeds("systemctl is-active commonty-ci-firewall commonty-ci-lan", timeout=30)
    box.succeed("nft list set inet commonty-ci lan4 | grep -F 44.10.0.0/24")
await_candidate("commonty-ci-executor reconcile < /tmp/owner/reconcile.json", 360)
box.succeed("commonty-ci-fixture verify /tmp/owner")
box.succeed(f"journalctl --no-pager | grep -F 'runs on {nix['engine']}'")
# what the job asked of the box and its LAN never arrived (a refused
# request would still be logged, as a 404)
box.fail("journalctl --no-pager -u web8080 | grep -F 'GET /job'")
lan.fail("journalctl --no-pager -u web80 | grep -F 'GET /job'")
internet.fail("journalctl --no-pager -u web25 -u web3333 | grep -F 'GET /job'")
with subtest("a network the box joins later is refused within seconds"):
    ci = "setpriv --reuid=commonty-ci --regid=commonty-ci --clear-groups curl -sS --max-time 5 -o /dev/null"
    box.succeed("ip addr add 45.0.0.5/24 dev eth1")
    box.succeed("curl -sS --max-time 5 -o /dev/null http://45.0.0.7/")
    box.wait_until_fails(f"{ci} http://45.0.0.7/", timeout=30)
    box.succeed(f"{ci} http://1.2.3.4/")
box.wait_until_succeeds("test -z \"$(find /data/ci-disks -type f ! -name .admit.lock -print -quit)\"", timeout=60)
box.wait_until_succeeds("! ps -eo comm | grep -qE '^(qemu-system-x86|cloud-hyperviso|passt)'", timeout=30)
