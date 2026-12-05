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
    assert box.succeed("cat /sys/class/watchdog/watchdog0/state").strip() == "active"
    box.fail("grep -q '^iTCO_wdt ' /proc/modules")

with subtest("its report says the watchdog restarted it"):
    box.wait_until_succeeds("systemctl start commonty-enrol.service", timeout=120)
    report()
    assert "wrong: restart: restarted by the watchdog at " in mail(), mail()
