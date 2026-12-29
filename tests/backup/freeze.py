import time

machine.wait_for_unit("multi-user.target")

ONE, TWO = [machine.succeed(f"readlink -f /dev/disk/by-id/virtio-{s}").strip() for s in ["one", "two"]]
# the boot partition of most computers is FAT, which Linux cannot freeze
MOUNTS = ["/f/xfs", "/f/btrfs", "/f/fat", "/f/ext4"]
ALL = " ".join(MOUNTS)

# ext4 in a volume in an encrypted partition, as many computers have it
machine.succeed(
    f"printf 'label: gpt\\nsize=320MiB\\nsize=128MiB\\n' | sfdisk -q {ONE}",
    "udevadm settle",
    f"mkfs.xfs -q {ONE}1",
    f"mkfs.vfat {ONE}2",
    f"printf 'label: gpt\\nsize=200MiB\\nsize=200MiB\\n' | sfdisk -q {TWO}",
    "udevadm settle",
    f"mkfs.btrfs -q {TWO}1",
    f"printf made-up | cryptsetup luksFormat -q --pbkdf-memory 32768 --pbkdf-force-iterations 4 --key-file=- {TWO}2",
    f"printf made-up | cryptsetup open --key-file=- {TWO}2 opened",
    "vgcreate -y vg /dev/mapper/opened && lvcreate -y -n v -l 100%FREE vg && mkfs.ext4 -q /dev/vg/v",
    "mkdir -p " + ALL,
    f"mount {ONE}1 /f/xfs && mount -t vfat {ONE}2 /f/fat && mount {TWO}1 /f/btrfs && mount /dev/vg/v /f/ext4",
)


def free(within=2):
    for m in MOUNTS:
        machine.succeed(f"timeout {within} sh -c 'date > {m}/date && sync -f {m}'")


def stopped(m):
    """a write there waits; one that waits cannot be ended, so it is left behind"""
    machine.succeed(f"rm -f /run/through; (date > {m}/date; touch /run/through) > /dev/null 2>&1 &")
    machine.succeed("sleep 2; test ! -e /run/through")


with subtest("free again whatever happens at whatever step"):
    print(machine.succeed(f"commonty-backup-disk freeze-all {ALL}", timeout=600))
    free()

with subtest("a service killed whole, with everything in it"):
    machine.succeed(
        # hangs once all of them are frozen, for a minute if nobody ends it
        "systemd-run --unit frozen -p KillMode=control-group "
        f"$(command -v commonty-backup-disk) freeze stop {1 + 1 + 3 * len(MOUNTS)} 60 {ALL}"
    )
    machine.wait_until_succeeds("ps -o state= -p $(systemctl show -P MainPID frozen) | grep -q T", timeout=60)
    stopped("/f/ext4")
    began = time.monotonic()
    machine.succeed("systemctl kill --signal=KILL frozen")
    machine.wait_until_succeeds("test -e /run/through", timeout=20)
    # by who stood beside it, and not because the minute was over
    assert time.monotonic() - began < 20
    free()
    machine.wait_until_fails("pgrep commonty-thaw", timeout=10)

with subtest("what another program has frozen stays so"):
    machine.succeed("fsfreeze -f /f/xfs")
    said = machine.fail(f"timeout 20 commonty-backup-disk freeze none 0 10 {ALL} 2>&1")
    assert "another program has a filesystem frozen" in said, said
    stopped("/f/xfs")
    machine.succeed("fsfreeze -u /f/xfs")
    free()
