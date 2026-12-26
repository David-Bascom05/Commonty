import shlex
import time

start_all()
box.wait_for_unit("multi-user.target")
box.succeed("test -c /dev/kvm")
box.wait_for_unit("commonty-ci-transport.service")
for m, port in ((internet, 80), (lan, 80), (box, 8080)):
    m.wait_for_unit("network-addresses-eth1.service")
    m.wait_for_open_port(port)
box.succeed("mkdir -p /tmp/owner /tmp/source/.commonty/workflows")
box.copy_from_host(nix["look"], "/tmp/source/look.py")
machine = box.succeed("cat /etc/machine-id").strip()
# The job looks around as root, then listens, and says so to the internet's
# server; it ends once the test has tried to come in
workflow = f"""name: reach
on: push
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@0000000000000000000000000000000000000000
      - run: |
          for i in $(seq 60); do python3 -c 'import urllib.request; urllib.request.urlopen("http://81.2.0.9/ok", timeout=5)' && break; sleep 1; done
          test "$(id -u)" = 0
          python3 look.py {nix['engine']} {machine}
          python3 -m http.server 9999 --bind 0.0.0.0 > /dev/null 2>&1 &
          server=$!; sleep 2
          python3 -c 'import urllib.request; urllib.request.urlopen("http://81.2.0.9/ok?listening", timeout=5)'
          sleep 25; kill $server
          printf 'actual isolated job\\n' > artifact.txt
      - uses: actions/upload-artifact@0000000000000000000000000000000000000000
        with:
          name: proof
          path: artifact.txt
"""
box.succeed("printf %s " + shlex.quote(workflow) + " > /tmp/source/.commonty/workflows/check.yml")
box.succeed("git -C /tmp/source init -b main && git -C /tmp/source -c user.name=fixture -c user.email=fixture@example.invalid add . "
            "&& git -C /tmp/source -c user.name=fixture -c user.email=fixture@example.invalid commit -m fixture")
image_hash = box.succeed("cat " + nix["imageHashFile"]).strip()
box.succeed(f"COMMONTY_CI_FIXTURE_NETWORK=Outbound COMMONTY_CI_FIXTURE_TIMEOUT=300 commonty-ci-fixture prepare /tmp/owner /tmp/source {image_hash}")
# it listens now, or it ended first: then its own log says why
for _ in range(300):
    if internet.execute("journalctl --no-pager -u web80 | grep -qF 'GET /ok?listening'")[0] == 0:
        break
    if box.execute("commonty-ci-executor reconcile < /tmp/owner/reconcile.json | jq -e '.state | IN(\"candidate\", \"unknown\", \"cancelled\")'")[0] == 0:
        raise Exception("the job ended before it listened:\n" + box.execute("commonty-ci-fixture verify /tmp/owner 2>&1")[1])
    time.sleep(1)
else:
    raise Exception("the job never listened")
# nothing comes in: the job's server answers on none of the box's addresses,
# and nothing the job's account runs on the box listens
for at in ("127.0.0.1", "81.2.0.5", "192.168.1.5"):
    box.fail(f"curl -s -m 3 http://{at}:9999/")
internet.fail("curl -s -m 3 http://81.2.0.5:9999/")
listening = box.succeed("ss -Hltnp | grep -E 'qemu|cloud-hyp|passt' || true")
assert not listening.strip(), listening
await_candidate("commonty-ci-executor reconcile < /tmp/owner/reconcile.json", 360)
# only a job whose steps all passed left the artifact this reads
box.succeed("commonty-ci-fixture verify /tmp/owner")
box.succeed(f"journalctl --no-pager | grep -F 'runs on {nix['engine']}'")
# its keys are gone with it
box.wait_until_succeeds("test -z \"$(find /data/ci-disks -type f ! -name .admit.lock -print -quit)\"", timeout=60)
box.succeed("test -z \"$(find /run -maxdepth 2 -path '/run/commonty-ci-*' \\( -name disk.key -o -name 'request.*' \\) -print -quit)\"")
