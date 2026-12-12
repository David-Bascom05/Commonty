import json, shlex

box.start()
box.wait_for_unit("multi-user.target")
box.succeed("test -c /dev/kvm")
box.wait_for_unit("commonty-ci-transport.service")
image_hash = box.succeed("cat " + nix["imageHashFile"]).strip()
size = json.loads(box.succeed("qemu-img info -U --output=json \"$(jq -r '.installed.images[].path' /etc/commonty-ci/config.json)\""))["virtual-size"]
assert size == 256 << 30, size
assert json.loads(box.succeed("cat /etc/commonty-ci/config.json"))["installed"]["maximum_scratch_bytes"] == 64 << 30


def job(byte, scratch, steps):
    root, source = f"/tmp/owner{byte}", f"/tmp/source{byte}"
    # the artifact the fixture's verify looks for (ci-vm.py's)
    workflow = "name: thin\non: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n" + "".join(
        "          " + line + "\n" for line in steps.splitlines()
    ) + "          printf 'actual isolated job\\n' > artifact.txt\n" + (
        "      - uses: actions/upload-artifact@0000000000000000000000000000000000000000\n"
        "        with:\n          name: proof\n          path: artifact.txt\n")
    box.succeed(f"mkdir -p {root} {source}/.commonty/workflows")
    box.succeed("printf %s " + shlex.quote(workflow) + f" > {source}/.commonty/workflows/check.yml")
    box.succeed(f"git -C {source} init -b main && git -C {source} -c user.name=fixture -c user.email=fixture@example.invalid add . "
                f"&& git -C {source} -c user.name=fixture -c user.email=fixture@example.invalid commit -m fixture")
    box.succeed(f"COMMONTY_CI_FIXTURE_JOB={byte} COMMONTY_CI_FIXTURE_SCRATCH_GIB={scratch} COMMONTY_CI_FIXTURE_TIMEOUT=300 "
                f"commonty-ci-fixture prepare {root} {source} {image_hash}")
    return root


# the job sees the image's whole 256 GiB disk, on a box giving it 32 GiB
root = job("11", 32, "test \"$(df -BG --output=size / | tail -1 | tr -dc 0-9)\" -gt 200")
box.wait_until_succeeds(f"commonty-ci-executor reconcile < {root}/reconcile.json | jq -e '.state == \"candidate\"'", timeout=360)
box.succeed(f"commonty-ci-fixture verify {root}")
# the attempt unit ends (and its dataset goes) just after its result
box.wait_until_succeeds("test -z \"$(find /data/ci-disks -type f ! -name .admit.lock -print -quit)\"", timeout=60)

# a job given 4 GiB (about 1.9 GiB for its disk) writing 3 GiB is stopped,
# says why, and leaves nothing behind
# DIAG: which part fails
r = job("13", 4, "true")
box.wait_until_succeeds(f"commonty-ci-executor reconcile < {r}/reconcile.json | jq -e '.state == \"candidate\" or .state == \"unknown\"'", timeout=360)
print("DIAG13", box.execute(f"commonty-ci-executor reconcile < {r}/reconcile.json | jq -r .state")[1])
r = job("14", 32, "dd if=/dev/zero of=fill bs=1M count=3072 conv=fsync; df -h . /tmp; mount | grep -E ' / | /tmp | /var'")
box.wait_until_succeeds(f"commonty-ci-executor reconcile < {r}/reconcile.json | jq -e '.state == \"candidate\" or .state == \"unknown\"'", timeout=360)
print("DIAG14", box.execute(f"commonty-ci-executor reconcile < {r}/reconcile.json | jq -r .state")[1])
print("DIAG14v", box.execute(f"commonty-ci-fixture verify {r} 2>&1 | tail -40")[1])
box.succeed("systemd-run --unit zlog -p StandardOutput=file:/tmp/zlog -p StandardError=file:/tmp/zlog -p Environment=PATH=/run/current-system/sw/bin sh -c 'while true; do date +%s; zfs list -H -p -o name,used,avail,quota -r tank/data; ls -ls /data/ci-disks/*/; sleep 1; done'")
root = job("12", 4, "dd if=/dev/zero of=fill bs=1M count=3072 conv=fsync")
# its disks on a dataset of their own, the job's scratch its quota: the hard cap
box.wait_until_succeeds("zfs list -H -p -o name,quota -r tank/data | grep -E '/ci-[0-9a-f]{64}[[:space:]]4294967296$'", timeout=120)
box.wait_until_succeeds(f"commonty-ci-executor reconcile < {root}/reconcile.json | jq -e '.state == \"unknown\"'", timeout=360)
print(box.execute("tail -c 6000 /tmp/zlog")[1])
box.succeed("journalctl --no-pager | grep -F 'stopped: the job wrote more than its scratch allows'")
# the attempt unit ends (and its dataset goes) just after its result
box.wait_until_succeeds("test -z \"$(find /data/ci-disks -type f ! -name .admit.lock -print -quit)\"", timeout=60)
box.fail("zfs list -H -o name -r tank/data | grep /ci-")
box.succeed("test -z \"$(find /run -maxdepth 2 -path '/run/commonty-ci-*/disk.key' -print -quit)\"")
box.fail("pgrep -f qemu-system-x86_64")
