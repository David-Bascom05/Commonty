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
# an attempt that died is not waited for (its unit's log says why)
box.wait_until_succeeds(f"commonty-ci-executor reconcile < {root}/reconcile.json | jq -e '.state | IN(\"candidate\", \"unknown\", \"cancelled\")'", timeout=360)
box.succeed(f"commonty-ci-executor reconcile < {root}/reconcile.json | jq -e '.state == \"candidate\"'")
box.succeed(f"commonty-ci-fixture verify {root}")
# the attempt unit ends (and its dataset goes) just after its result
box.wait_until_succeeds("test -z \"$(find /data/ci-disks -type f ! -name .admit.lock -print -quit)\"", timeout=60)

# a job given 4 GiB (about 1.9 GiB for its disk) writing 3 GiB is stopped,
# says why, and leaves nothing behind
root = job("12", 4, "dd if=/dev/zero of=fill bs=1M count=3072 conv=fsync")
# its disks on a dataset of their own, the job's scratch its quota: the hard cap
box.wait_until_succeeds("zfs list -H -p -o name,quota -r tank/data | grep -E '/ci-[0-9a-f]{64}[[:space:]]4294967296$'", timeout=120)
# encrypted as its own root, under a key given on a pipe and written nowhere
box.succeed("zfs get -H -o value encryption,keyformat,keylocation,keystatus $(zfs list -H -o name -r tank/data | grep -E '/ci-[0-9a-f]{64}$') "
            "| tr '\n' ' ' | grep -Fx 'aes-256-gcm raw prompt available '")
box.wait_until_succeeds(f"commonty-ci-executor reconcile < {root}/reconcile.json | jq -e '.state == \"unknown\"'", timeout=360)
box.succeed("journalctl --no-pager | grep -F 'stopped: the job wrote more than its scratch allows'")
# the attempt unit ends (and its dataset goes) just after its result
box.wait_until_succeeds("test -z \"$(find /data/ci-disks -type f ! -name .admit.lock -print -quit)\"", timeout=60)
box.fail("zfs list -H -o name -r tank/data | grep /ci-")
box.succeed("test -z \"$(find /run -maxdepth 2 -path '/run/commonty-ci-*/disk.key' -print -quit)\"")
box.fail("ps -eo comm | grep -qE '^(qemu-system-x86|cloud-hyperviso|passt)'")
