ready(laptop, installer)

with subtest("a machine that is not the one on the screen gets nothing"):
    wrong = "SHA256:" + "A" * 43
    out = laptop.fail(
        f"cd /tmp && {INSTALL} --fingerprint {wrong} --system-disk {SYSTEM} "
        f"--test-machine --yes --store-paths {nix['disko']} {nix['toplevel']} 2>&1"
    )
    assert "this is not that machine" in out, out

with subtest("nothing is erased when a check fails"):
    out = laptop.fail(
        f"cd /tmp && {INSTALL} --fingerprint {fingerprint(installer)} "
        f"--system-disk /dev/disk/by-id/virtio-root --test-machine --yes "
        f"--store-paths {nix['disko']} {nix['toplevel']} 2>&1"
    )
    assert "nothing was erased" in out and "in use" in out, out
    out = laptop.fail(
        f"cd /tmp && {INSTALL} --fingerprint {fingerprint(installer)} "
        f"--system-disk {SYSTEM} --yes "
        f"--store-paths {nix['disko']} {nix['toplevel']} 2>&1"
    )
    assert "under 128 GB" in out, out
    installer.fail(f"test -e {SYSTEM}-part1")

with subtest("probe says what the machine is"):
    out = laptop.succeed(
        f"cd /tmp && commonty probe root@installer -i /etc/admin-key "
        f"--fingerprint {fingerprint(installer)}"
    )
    assert "virtio-system" in out and "(in use)" in out, out

with subtest("an empty disk becomes a box"):
    install(laptop, installer)
    text = laptop.succeed("cat /tmp/fleet/fleet/boxes/box.json")
    written = json.loads(text)
    wanted = nix["facts"]
    # no disk's serial is kept: only the random ids of the partitions made
    assert "by-id" not in text and "virtio-" not in text, text
    assert written["disks"] == {
        "system": [zfs_partition(installer, SYSTEM, "disk-tank0-zfs")],
        "data": [zfs_partition(installer, DATA, "disk-data0-zfs")],
    }, written
    assert written["hostId"] == wanted["hostId"], written
    assert set(wanted["initrdModules"]) <= set(written["initrdModules"]), written

move_to(installer, box)
first_boot(box)

with subtest("it runs from encrypted pools"):
    mounts = box.succeed("findmnt -rn -t zfs -o TARGET,SOURCE")
    for line in [
        "/ tank/enc/system/root",
        "/nix tank/enc/system/nix",
        "/var tank/enc/system/var",
        "/data tank/enc/data",
        # the data disk is a pool of its own, never part of a mirror or stripe
        "/disks/data0 data0/enc/data",
    ]:
        assert line in mounts.splitlines(), mounts
    assert box.succeed("zpool list -H -o name").split() == ["data0", "tank"]
    for dataset in ["tank/enc", "tank/enc/system/var", "data0/enc/data"]:
        assert box.succeed(f"zfs get -H -o value encryption {dataset}").strip() == "aes-256-gcm"
    assert box.succeed("zfs get -H -o value reservation tank/enc/system").strip() == "512M"
    box.succeed("systemctl is-active commonty-disk-check.service")

with subtest("anything outside the encrypted root is caught"):
    box.succeed("zfs create -o mountpoint=none tank/stray")
    box.fail("systemctl restart commonty-disk-check.service")
    box.succeed("journalctl -u commonty-disk-check -o cat | grep 'tank/stray is outside'")
    box.succeed("zfs destroy tank/stray", "systemctl restart commonty-disk-check.service")

with subtest("the boot files are the box's own, and Secure Boot is on"):
    status = box.succeed("bootctl status")
    assert "Secure Boot: enabled (user)" in status, status
    box.succeed("sbctl verify")

with subtest("it restarts and comes back"):
    box.succeed("echo kept > /data/proof")
    box.shutdown()
    box.start(allow_reboot=True)
    box.wait_for_unit("multi-user.target")
    box.succeed("grep kept /data/proof")
