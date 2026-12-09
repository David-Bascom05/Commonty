import subprocess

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
        box.succeed(f"findmnt -rn /disks/{pool}", f"echo kept > /disks/{pool}/proof")
    box.succeed("systemctl is-active commonty-disk-check.service")

gone = pools[1]
serial = nix["serials"][1]

with subtest("a disk pulled out: only its pool is hurt, the box keeps running"):
    box.send_monitor_command(f"device_del disk-{serial}")
    # ZFS notices on the next write
    box.execute(f"echo more > /disks/{gone}/poke; sync")
    box.wait_until_succeeds(f"! zpool status -x {gone} | grep -q 'is healthy'", timeout=120)
    for pool in pools:
        if pool != gone:
            box.succeed(f"grep kept /disks/{pool}/proof")
    box.succeed("systemctl is-system-running --wait | grep -qE 'running|degraded'")

with subtest("it boots with a blank disk in that one's place, and says which is missing"):
    box.shutdown()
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
    box.succeed(f"journalctl -u commonty-disk-check -o cat | grep '{gone} is not here'")
