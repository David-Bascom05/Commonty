# A box whose kernel hangs: the machine's watchdog restarts it, it unlocks by
# itself, and its report says the watchdog restarted it
reporting()

with subtest("the machine's own watchdog is fed, and the last boot ended cleanly"):
    assert box.succeed("cat /sys/class/watchdog/watchdog0/identity").strip() == "i6300ESB timer"
    assert box.succeed("cat /sys/class/watchdog/watchdog0/state").strip() == "active"
    # the chipset's own timer (QEMU's is Intel's) is never loaded beside it:
    # its driver lifts the chipset's reboot guard while it loads
    box.fail("test -e /sys/class/watchdog/watchdog1")
    box.fail("grep -q '^iTCO_wdt ' /proc/modules")
    box.succeed("grep -q '^clean ' /var/lib/commonty/watchdog/last")
    report()
    assert "restart:" not in mail(), mail()

# a record cut short, or a kind of dump with none of the lines we quote: the
# unit must not fail on it, or "running" is never written again and every later
# boot reads the same record and fails the same way. Before the hang: in a boot
# the watchdog caused, its word stands over a crash
with subtest("a crash record with nothing to quote does not fail the unit"):
    box.succeed("systemctl stop commonty-watchdog.service")
    box.succeed(
        "cd /var/lib/commonty/watchdog && rm last && echo an-earlier-boot >running"
        " && touch -d '1 hour ago' running"
    )
    for record in ["cut sho", "<4>[    1.000000] nothing to quote"]:
        box.succeed("mkdir -p /var/lib/systemd/pstore/1")
        box.succeed(f"echo '{record}' >/var/lib/systemd/pstore/1/dmesg.txt")
        box.succeed("systemctl restart commonty-watchdog.service || { journalctl -u commonty-watchdog -o cat; false; }")
        box.succeed("grep -q '^crashed ' /var/lib/commonty/watchdog/last")
        box.succeed("test \"$(cat /var/lib/commonty/watchdog/running)\" = \"$(cat /proc/sys/kernel/random/boot_id)\"")
        box.succeed(
            "systemctl stop commonty-watchdog.service && cd /var/lib/commonty/watchdog"
            " && rm last && echo an-earlier-boot >running && touch -d '1 hour ago' running"
        )

# a power cut, or a hang that left no record, on a box that never kept one
with subtest("an unclean end where no crash record was ever kept does not fail the unit"):
    box.succeed("mv /var/lib/systemd/pstore /var/lib/systemd/pstore-aside")
    box.succeed("systemctl restart commonty-watchdog.service || { journalctl -u commonty-watchdog -o cat; false; }")
    box.succeed("grep -q '^unclean ' /var/lib/commonty/watchdog/last")
    box.succeed("test \"$(cat /var/lib/commonty/watchdog/running)\" = \"$(cat /proc/sys/kernel/random/boot_id)\"")
    box.succeed("systemctl stop commonty-watchdog.service && mv /var/lib/commonty/watchdog/last /var/lib/commonty/watchdog/last-aside")
    box.succeed("mv /var/lib/systemd/pstore-aside /var/lib/systemd/pstore")
    # as this boot had it: the last one ended cleanly
    box.succeed("rm /var/lib/systemd/pstore/1/dmesg.txt && echo clean >/var/lib/commonty/watchdog/running")
    box.succeed("systemctl start commonty-watchdog.service && grep -q '^clean ' /var/lib/commonty/watchdog/last")

with subtest("a hung kernel: the watchdog restarts it and it unlocks by itself"):
    before = boot_id()
    # no restart by the kernel after its panic: only the watchdog is left
    box.succeed("sysctl -w kernel.panic=0")
    box.execute("nohup sh -c 'sleep 2; echo c > /proc/sysrq-trigger' >/dev/null 2>&1 &")
    box.connected = False
    box.connect()
    box.wait_for_unit("multi-user.target")
    assert boot_id() != before
    box.succeed("journalctl -b -o cat | grep -F 'unlock: unlocked ('")
    box.succeed("test $(( $(cat /sys/class/watchdog/watchdog0/bootstatus) & 32 )) = 32")
    box.succeed("grep -q '^watchdog ' /var/lib/commonty/watchdog/last")
    # with the crash before it, out of the log the kernel left in the firmware
    box.succeed("grep -F 'Kernel panic - not syncing: sysrq triggered crash' /var/lib/commonty/watchdog/crash")
    assert box.succeed("cat /sys/class/watchdog/watchdog0/state").strip() == "active"
    box.fail("grep -q '^iTCO_wdt ' /proc/modules")

with subtest("its report says the watchdog restarted it"):
    box.wait_until_succeeds("systemctl start commonty-enrol.service", timeout=120)
    report()
    assert "wrong: restart: restarted by the watchdog at " in mail(), mail()
