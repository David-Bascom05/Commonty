box.wait_for_unit("test-pool.service")
box.wait_for_unit("serves.service")
box.succeed("systemctl start disks-data0.mount && echo kept > /disks/data0/proof && zpool sync data0")

image = box.state_dir / "empty0.qcow2"


def monitor(command):
    said = box.send_monitor_command(command)
    assert "Error" not in said, f"{command}: {said}"
    return said


def unplug():
    # the whole device goes, as a pulled USB disk does, not only its backing
    qtree = monitor("info qtree")
    name = None
    for line in qtree.splitlines():
        if "dev: virtio-blk-pci" in line:
            name = line.split('id "')[1].split('"')[0]
        if 'serial = "data0"' in line:
            break
    assert name, f"the data disk's device has no name to unplug it by:\n{qtree}"
    monitor(f"device_del {name}")
    box.wait_until_succeeds("test ! -e /dev/disk/by-id/virtio-data0", timeout=60)


def plug(n):
    monitor(f"drive_add 0 if=none,id=back{n},file={image},format=qcow2")
    monitor(f"device_add virtio-blk-pci,id=disk{n},drive=back{n},serial=data0")
    box.wait_until_succeeds("test -e /dev/disk/by-id/virtio-data0", timeout=60)


def poke():
    # ZFS notices a missing disk on its next write, made where nothing waits on it
    box.succeed(
        "systemd-run --collect -p TimeoutStopSec=5s sh -c "
        "'dd if=/dev/urandom of=/disks/data0/poke bs=1M count=4 conv=fsync; zpool scrub data0'"
    )
    box.wait_until_succeeds("grep -qx SUSPENDED /proc/spl/kstat/zfs/data0/state", timeout=120)


with subtest("what happens without the mend: the pool stays suspended with its disk back"):
    box.succeed("systemctl stop commonty-disk-back.timer && systemctl mask --runtime commonty-disk-back.service")
    unplug()
    poke()
    plug(1)
    box.sleep(20)
    box.succeed("grep -qx SUSPENDED /proc/spl/kstat/zfs/data0/state")

with subtest("with it, the disk is taken back and served again"):
    before = box.succeed("systemctl show -p InvocationID --value serves.service")
    box.succeed("systemctl unmask --runtime commonty-disk-back.service")
    box.succeed("systemctl start commonty-disk-back.service")
    print(box.succeed("journalctl -u commonty-disk-back -u commonty-disk-clear-data0 -o cat; zpool status -v data0"))
    box.succeed("grep -qx ONLINE /proc/spl/kstat/zfs/data0/state")
    box.succeed("grep -qx kept /disks/data0/proof", "echo again > /disks/data0/after && zpool sync data0")
    assert box.succeed("systemctl show -p InvocationID --value serves.service") != before

with subtest("a replug is noticed by itself"):
    unplug()
    poke()
    plug(2)
    box.wait_until_succeeds("grep -qx ONLINE /proc/spl/kstat/zfs/data0/state", timeout=180)
    box.succeed("grep -qx again /disks/data0/after")
