# where the install's one-time key sits in the TPM until the box enrols
INSTALL_KEY = "0x01800c0e"


def unlocked_by(how):
    line = shlex.quote(f"unlock: unlocked ({how})")
    box.wait_until_succeeds(f"journalctl -b -o cat | grep -F {line}", timeout=60)


def power_cycle():
    box.crash()
    box.start(allow_reboot=True)


def waits_saying(machine, text):
    # searched whole: the driver's own wait reads a line a second, and falls
    # minutes behind a booting machine
    retry(lambda _: f"unlock: {text}" in machine.get_console_log(), 300)


def up():
    waits_saying(box, "unlocked (")
    box.connect()
    box.wait_for_unit("multi-user.target")


worker.start()
worker.wait_for_unit("unlock.service")
worker.wait_for_unit("dnsmasq.service")
ready(laptop, installer)

with subtest("the install gives the pools the box's own key"):
    install(laptop, installer)
    # nothing that opens the disks is written to the boot partition
    left = installer.succeed(
        f"mkdir -p /tmp/esp && mount {SYSTEM}-part1 /tmp/esp "
        "&& ls /tmp/esp/commonty/unlock && umount /tmp/esp"
    )
    assert left.split() == ["recovery.age"], left
    first_copy = laptop.succeed("base64 -w0 /tmp/fleet/recovery/box.age")
move_to(installer, box)
first_boot(box)

with subtest("until it enrols, the box opens with the install's key"):
    unlocked_by("the install's key")
    # asked again until the network is up and the service has answered
    box.wait_until_succeeds(
        "systemctl start commonty-enrol.service && "
        "journalctl -u commonty-enrol -o cat | grep 'waiting for the admin'",
        timeout=120,
    )
    box.succeed(f"tpm2_nvreadpublic {INSTALL_KEY}")
    box.fail("test -e /run/commonty")

with subtest("the admin enrols it, and the install's key is destroyed"):
    enrol(laptop, box)
    box.fail(f"tpm2_nvreadpublic {INSTALL_KEY}")
    assert laptop.succeed("base64 -w0 /tmp/fleet/recovery/box.age") != first_copy

laptop.succeed(f"cp {nix['recoveryKey']} /tmp/recovery-key")
disk_key = laptop.succeed(
    "commonty recover /tmp/fleet/recovery/box.age -i /tmp/recovery-key"
).strip()

with subtest("at home it restarts by itself, from both halves"):
    box.shutdown()
    box.start(allow_reboot=True)
    up()
    unlocked_by("both halves")
    box.wait_until_succeeds("systemctl start commonty-enrol.service", timeout=120)

with subtest("with the service unreachable it waits, then comes up by itself"):
    worker.succeed("systemctl kill -s STOP unlock.service")
    power_cycle()
    waits_saying(box, "the unlock service cannot be reached")
    worker.succeed("systemctl kill -s CONT unlock.service")
    up()
    unlocked_by("both halves")

with subtest("marked stolen it stays shut, and only its own disk key opens it"):
    admin(laptop, "stolen box")
    power_cycle()
    waits_saying(box, "the unlock service refused this box")
    box.send_console("0" * 64 + "\n")
    waits_saying(box, "that is not this box's disk key")
    box.send_console(disk_key + "\n")
    up()
    unlocked_by("typed")
    assert "STOLEN" in admin(laptop, "status")
    admin(laptop, "found box")

with subtest("somewhere new it waits until approved"):
    # another house: a router the box has not seen, behind another address
    worker.succeed(
        "ip link set eth1 address 02:00:00:00:00:99",
        "echo 203.0.113.9 > /run/public-ip",
    )
    # the laptop forgets the router's old address, as it would in time
    laptop.succeed("ip neigh flush dev eth1")
    power_cycle()
    waits_saying(box, "this box started somewhere new")
    assert "WAITING at 203.0.113.9" in admin(laptop, "status")
    admin(laptop, "approve box")
    up()
    unlocked_by("both halves")
    box.shutdown()

with subtest("the disks in another machine open for nobody"):
    for name in ["empty0.qcow2", "empty1.qcow2"]:
        shutil.copy(box.state_dir / name, thief.state_dir / name)
    thief.start(allow_reboot=True)
    waits_saying(thief, "the TPM will not sign under this boot")
    assert "unlock: unlocked" not in thief.get_console_log()
    thief.crash()
