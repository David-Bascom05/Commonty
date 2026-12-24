import time

box.wait_for_unit("test-pool.service")
box.wait_for_unit("serves.service")
box.succeed("systemctl start disks-data0.mount && echo kept > /disks/data0/proof && zpool sync data0")

image = box.state_dir / "empty0.qcow2"


def monitor(command):
    said = box.send_monitor_command(command)
    assert "Error" not in said, f"{command}: {said}"
    return said


def unplug(n):
    # the whole device goes, as a pulled USB disk does, not only its backing
    monitor(f"device_del disk{n}")
    box.wait_until_succeeds("test ! -e /dev/disk/by-id/virtio-data0", timeout=60)


def plug(n):
    monitor(f"drive_add 0 if=none,id=back{n},file={image},format=qcow2")
    monitor(f"device_add virtio-blk-pci,id=disk{n},drive=back{n},serial=data0")
    box.wait_until_succeeds("test -e /dev/disk/by-partlabel/disk-data0-zfs", timeout=300)


def poke():
    # ZFS notices a missing disk when it next asks for it: a scrub does, at once
    # in a unit of its own: stuck on a disk that does not answer, it would hold
    # the test's shell, and so the shutdown this test times
    box.succeed("systemd-run --collect -p TimeoutStopSec=5s /run/current-system/sw/bin/zpool scrub data0")
    box.wait_until_succeeds("grep -qx SUSPENDED /proc/spl/kstat/zfs/data0/state", timeout=300)


with subtest("what happens without the mend: the pool stays suspended with its disk back"):
    # held off by a condition: a runtime mask does not reach a unit in /etc
    box.succeed(
        "mkdir -p /run/systemd/system/commonty-disk-back.service.d",
        "printf '[Unit]\\nConditionPathExists=/run/mend\\n' > /run/systemd/system/commonty-disk-back.service.d/held.conf",
        "systemctl daemon-reload",
    )
    # nor a run that began before
    # (not a pipe into grep: the test's shell has pipefail, and is-active fails for
    # "activating", so that would pass at once)
    box.wait_until_succeeds('test "$(systemctl is-active commonty-disk-back.service)" != activating')
    unplug(0)
    poke()
    plug(1)
    box.sleep(20)
    box.succeed("grep -qx SUSPENDED /proc/spl/kstat/zfs/data0/state")

with subtest("with it, the disk is taken back and served again"):
    before = box.succeed("systemctl show -p InvocationID --value serves.service")
    box.succeed("touch /run/mend")
    box.succeed("systemctl start commonty-disk-back.service")
    print(box.succeed("journalctl -u commonty-disk-back -u commonty-disk-clear-data0 -o cat; zpool status -v data0"))
    box.succeed("grep -qx ONLINE /proc/spl/kstat/zfs/data0/state")
    box.succeed("grep -qx kept /disks/data0/proof", "echo again > /disks/data0/after && zpool sync data0")
    assert box.succeed("systemctl show -p InvocationID --value serves.service") != before
    # the scrub leaves no error behind that would be reported for ever
    box.wait_until_succeeds("zpool status -x data0 | grep -q 'is healthy'", timeout=600)

with subtest("a replug is noticed by itself"):
    unplug(1)
    poke()
    plug(2)
    box.wait_until_succeeds("grep -qx ONLINE /proc/spl/kstat/zfs/data0/state", timeout=180)
    box.succeed("grep -qx again /disks/data0/after")

with subtest("a disk that is there and does not answer is reported, and holds nothing up"):
    # its drive taken away under it: the device stays, every read and write fails
    monitor("drive_del back2")
    poke()
    # not left out for the replugs above
    box.succeed("rm -f /var/lib/commonty/disk-back/data0.times")
    status, _ = box.execute("timeout 250 systemctl start commonty-disk-back.service")
    print(box.execute(
        "journalctl -u commonty-disk-back -o short-monotonic | tail -20; "
        "ps axo pid,stat,wchan:32,args | grep -E '[z]pool|[z]fs |[d]isk-back'; "
        "cat /proc/spl/kstat/zfs/data0/state /var/lib/commonty/disk-back/data0.note"
    )[1])
    assert status == 0, f"the service did not finish: {status}"
    box.succeed("grep -q 'a restart of the box brings it back' /var/lib/commonty/disk-back/data0.note")
    # whether zed happens to be stuck or not, it cannot hold the shutdown long
    assert box.succeed("systemctl show -p TimeoutStopUSec --value zfs-zed.service").strip() == "5s"
    started = time.monotonic()
    box.shutdown()
    took = time.monotonic() - started
    assert took < 60, f"shutdown took {took:.0f} s"
