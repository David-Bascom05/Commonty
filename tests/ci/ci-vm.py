box.start()
box.wait_for_unit("multi-user.target")
box.succeed("test -c /dev/kvm")
box.wait_for_unit("commonty-ci-transport.service")
box.succeed("mkdir -p /tmp/owner /tmp/source/.commonty/workflows")
# The job probes host paths and has no network device; the artifact must travel
# through the real pinned engine's upload/download adapter before guest cleanup.
workflow = """name: isolation
on: push
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - run: |
          test ! -e /data/ci
          test ! -e /run/commonty-ci
          test ! -e /etc/commonty-ci/config.json
          test -z \"$(ls /sys/class/net | grep -vE '^(lo|docker0)$')\"
          printf 'actual isolated job\\n' > artifact.txt
""" + "".join("          " + l + "\n" for l in nix["jobCheck"].splitlines()) + """      - uses: actions/upload-artifact@0000000000000000000000000000000000000000
        with:
          name: proof
          path: artifact.txt
"""
box.succeed("printf %s " + __import__('shlex').quote(workflow) + " > /tmp/source/.commonty/workflows/check.yml")
box.succeed("git -C /tmp/source init -b main && git -C /tmp/source -c user.name=fixture -c user.email=fixture@example.invalid add . && git -C /tmp/source -c user.name=fixture -c user.email=fixture@example.invalid commit -m fixture")
image_hash = box.succeed("cat " + nix["imageHashFile"]).strip()
box.succeed(f"COMMONTY_CI_FIXTURE_NETWORK={nix.get('network', 'None')} COMMONTY_CI_FIXTURE_MEMORY_MIB={nix['memoryMiB']} COMMONTY_CI_FIXTURE_SCRATCH_GIB={nix['scratchGiB']} "
            f"COMMONTY_CI_FIXTURE_TIMEOUT={int(nix['candidateTimeout']) - 60} "
            "commonty-ci-fixture prepare /tmp/owner /tmp/source " + image_hash)
# There is no controller in this VM. Once authorized, computation and candidate
# persistence must complete despite that entire outage.
# an attempt that died is not waited for (its unit's log says why)
box.wait_until_succeeds("commonty-ci-executor reconcile < /tmp/owner/reconcile.json | jq -e '.state | IN(\"candidate\", \"unknown\", \"cancelled\")'", timeout=int(nix.get("candidateTimeout", "360")))
box.succeed("commonty-ci-executor reconcile < /tmp/owner/reconcile.json | jq -e '.state == \"candidate\"'")
box.succeed("commonty-ci-fixture verify /tmp/owner")
# on the engine the box runs Linux jobs on, and none of it left running
engine = nix.get("engine", "cloud-hypervisor")
box.succeed(f"journalctl --no-pager | grep -F 'runs on {engine}'")
box.succeed("test -z \"$(find /run/commonty-ci/inbox -type f -print -quit)\"")
# the attempt unit ends (and its dataset goes) just after its result
box.wait_until_succeeds("test -z \"$(find /data/ci-disks -type f ! -name .admit.lock -print -quit)\"", timeout=60)
box.succeed("test -z \"$(find /run -maxdepth 2 -path '/run/commonty-ci-*/disk.key' -print -quit)\"")
box.wait_until_succeeds("! ps -eo comm | grep -qE '^(qemu-system-x86|cloud-hyperviso|passt)'", timeout=30)
# The independent host rule blocks local/metadata/LAN sockets for every attempt.
box.fail("runuser -u commonty-ci -- curl --connect-timeout 2 http://127.0.0.1:80")
box.succeed("nft list table inet commonty-ci | grep -F '169.254.0.0/16'")
box.succeed("commonty-ci-executor reconcile < /tmp/owner/reconcile.json | jq -e '.state == \"candidate\"'")
