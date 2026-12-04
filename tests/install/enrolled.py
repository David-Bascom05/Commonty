# A box from an empty disk to enrolled, with the real unlock. What it ends as is
# the test's output: the tests that need such a box start from it (restore.py)
import os

# where the install's one-time key sits in the TPM until the box enrols
INSTALL_KEY = "0x01800c0e"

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
    first_copy = laptop.succeed("base64 -w0 /tmp/fleet/fleet/recovery/box.age")
move_to(installer, box)
first_boot(box)

with subtest("until it enrols, the box opens with the install's key"):
    line = shlex.quote("unlock: unlocked (the install's key)")
    box.succeed(f"journalctl -b -o cat | grep -F {line}")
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
    assert laptop.succeed("base64 -w0 /tmp/fleet/fleet/recovery/box.age") != first_copy

box.shutdown()
laptop.succeed("tar -cf /tmp/fleet.tar -C /tmp fleet")
laptop.copy_from_vm("/tmp/fleet.tar")
worker.copy_from_vm("/var/lib/unlock/state.json")
save(box, os.environ["out"])
