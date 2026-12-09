import subprocess
import time

pools = [f"data{i}" for i in range(len(nix["serials"]))]

ready(laptop, installer)

with subtest("each data disk is a pool of its own"):
    install(laptop, installer)
    move_to(installer, box)
    first_boot(box)
    assert box.succeed("zpool list -H -o name").split() == sorted(pools + ["tank"])
    for pool in pools:
        status = box.succeed(f"zpool status {pool}")
        assert "mirror" not in status and "raidz" not in status, status
        assert box.succeed(f"zfs get -H -o value encryption {pool}/enc/data").strip() == "aes-256-gcm"
        box.succeed(f"findmnt -rn /disks/{pool}", f"echo kept > /disks/{pool}/proof", f"zpool sync {pool}")
    box.succeed("systemctl is-active commonty-disk-check.service")

gone = pools[1]

with subtest("a disk pulled out: only its pool is hurt, the box keeps running"):
    # its drive taken away under it: every read and write of it fails from now on
    blocks = box.send_monitor_command("info block")
    drive = next(l.split(":")[0].split()[0] for l in blocks.splitlines() if "empty2.qcow2" in l)
    box.send_monitor_command(f"drive_del {drive}")
    # ZFS notices on its next I/O, made in the background: nothing here waits on that disk
    # (in a unit of its own, as a service writing there would be: stopped as one)
    box.succeed(
        f"systemd-run --unit poke -p TimeoutStopSec=5s sh -c "
        f"'dd if=/dev/urandom of=/disks/{gone}/poke bs=1M count=4 conv=fsync; zpool scrub {gone}'"
    )
    box.wait_until_succeeds(f"timeout 10 zpool status -x {gone} | grep -qE 'SUSPENDED|UNAVAIL|FAULTED|suspended'", timeout=120)
    box.succeed(f"timeout 10 zpool get -H -o value failmode {gone} | grep -qx continue")
    for pool in pools:
        if pool != gone:
            box.succeed(f"grep kept /disks/{pool}/proof")
    box.succeed("timeout 60 systemctl is-system-running --wait | grep -qE 'running|degraded'")

with subtest("it shuts down as any box does, the dead disk let go of"):
    # an update reboot must never wait on the disk: a plain shutdown, bounded
    started = time.monotonic()
    box.shutdown()
    took = time.monotonic() - started
    # every wait on the dead disk is bounded: a stuck stop, the last sync, the
    # last kill (systemd-shutdown), each in its own timeout
    assert took < 60, f"shutdown took {took:.0f} s"

with subtest("it boots with a blank disk in that one's place, and says which is missing"):
    # a new, empty disk where the pulled one was
    subprocess.run(
        [nix["qemuImg"], "create", "-q", "-f", "qcow2", str(box.state_dir / "empty2.qcow2"), "1G"],
        check=True,
    )
    box.start(allow_reboot=True)
    box.wait_for_unit("multi-user.target")
    assert gone not in box.succeed("zpool list -H -o name").split()
    for pool in pools:
        if pool != gone:
            box.succeed(f"grep kept /disks/{pool}/proof")
    box.succeed("systemctl is-active commonty-disk-check.service")
    # the last shutdown let go of the failed pool instead of waiting on it
    box.succeed(f"journalctl -b -1 -u commonty-data-pools-release -o cat | grep 'failed data pool(s) {gone}: stopping without unmounting'")
    box.succeed(f"journalctl -u commonty-disk-check -o cat | grep '{gone} is not here'")
