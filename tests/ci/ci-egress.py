import shlex

start_all()
box.wait_for_unit("multi-user.target")
box.succeed("test -c /dev/kvm")
box.wait_for_unit("commonty-ci-transport.service")
# a simple service is active once started, before Python listens, and an
# address is set by its own unit: wait for both, never for the unit alone
for m, port in ((internet, 80), (lan, 80), (box, 8080)):
    m.wait_for_unit("network-addresses-eth1.service")
    m.wait_for_open_port(port)
# the box itself reaches both: only the job's sockets are held back
box.succeed("curl -sf --max-time 5 http://81.2.0.9/ok && curl -sf --max-time 5 http://192.168.1.7/ok")
box.succeed("mkdir -p /tmp/owner /tmp/source/.commonty/workflows")
# The job waits for its network (DHCP from the engine's stack), reaches the
# internet's server, and nothing of the box: its own addresses, its LAN, the
# engine's gateway or the cloud metadata address
probe = "python3 -c 'import sys, urllib.request; urllib.request.urlopen(sys.argv[1], timeout=5)'"
steps = f"""for i in $(seq 60); do {probe} http://81.2.0.9/ok && break; sleep 1; done
{probe} http://81.2.0.9/ok || exit 1
{probe} http://81.2.0.5:8080/job && exit 1 || true
{probe} http://192.168.1.5:8080/job && exit 1 || true
{probe} http://192.168.1.7/job && exit 1 || true
{probe} http://10.0.2.2:8080/job && exit 1 || true
{probe} http://169.254.169.254/job && exit 1 || true
printf 'actual isolated job\\n' > artifact.txt"""
workflow = "name: egress\non: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n" + "".join(
    "          " + line + "\n" for line in steps.splitlines()
) + ("      - uses: actions/upload-artifact@0000000000000000000000000000000000000000\n"
     "        with:\n          name: proof\n          path: artifact.txt\n")
box.succeed("printf %s " + shlex.quote(workflow) + " > /tmp/source/.commonty/workflows/check.yml")
box.succeed("git -C /tmp/source init -b main && git -C /tmp/source -c user.name=fixture -c user.email=fixture@example.invalid add . "
            "&& git -C /tmp/source -c user.name=fixture -c user.email=fixture@example.invalid commit -m fixture")
image_hash = box.succeed("cat " + nix["imageHashFile"]).strip()
box.succeed(f"COMMONTY_CI_FIXTURE_NETWORK=Outbound COMMONTY_CI_FIXTURE_TIMEOUT=300 commonty-ci-fixture prepare /tmp/owner /tmp/source {image_hash}")
# an attempt that died is not waited for (its unit's log says why)
box.wait_until_succeeds("commonty-ci-executor reconcile < /tmp/owner/reconcile.json | jq -e '.state | IN(\"candidate\", \"unknown\", \"cancelled\")'", timeout=360)
box.succeed("commonty-ci-executor reconcile < /tmp/owner/reconcile.json | jq -e '.state == \"candidate\"'")
box.succeed("commonty-ci-fixture verify /tmp/owner")
box.succeed(f"journalctl --no-pager | grep -F 'runs on {nix['engine']}'")
# what the job asked of the box and its LAN never arrived (a refused
# request would still be logged, as a 404)
box.fail("journalctl --no-pager -u web8080 | grep -F 'GET /job'")
lan.fail("journalctl --no-pager -u web80 | grep -F 'GET /job'")
box.wait_until_succeeds("test -z \"$(find /data/ci-disks -type f ! -name .admit.lock -print -quit)\"", timeout=60)
box.wait_until_succeeds("! ps -eo comm | grep -qE '^(qemu-system-x86|cloud-hyperviso|passt)'", timeout=30)
