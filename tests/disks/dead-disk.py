import time

box.wait_for_unit("test-pool.service")
box.wait_for_unit("commonty-data-pools-release.service")

with subtest("a data disk dies, and is noticed"):
    blocks = box.send_monitor_command("info block")
    drive = next(l.split(":")[0].split()[0] for l in blocks.splitlines() if "empty0.qcow2" in l)
    box.send_monitor_command(f"drive_del {drive}")
    # a service writing there, as the storage server would
    box.succeed(
        "systemd-run --unit poke -p TimeoutStopSec=5s sh -c "
        "'dd if=/dev/urandom of=/disks/data0/poke bs=1M count=4 conv=fsync; zpool scrub data0'"
    )
    box.wait_until_succeeds(
        "timeout 10 zpool status -x data0 | grep -qE 'SUSPENDED|UNAVAIL|FAULTED|suspended'", timeout=120
    )

with subtest("the box shuts down within a minute all the same"):
    started = time.monotonic()
    box.shutdown()
    took = time.monotonic() - started
    assert took < 60, f"shutdown took {took:.0f} s"

# scratch: another derivation
