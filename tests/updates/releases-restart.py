laptop.succeed(
    f"cp {nix['spareKey']} /tmp/spare && chmod 600 /tmp/spare",
    # this old key format does not carry its public half
    f"echo {shlex.quote(str(nix['sparePublicKey']))} > /tmp/spare.pub",
)

with subtest("no restart while the disks could not be opened again"):
    before = boot_id()
    worker.succeed("systemctl kill -s STOP unlock.service")
    n = publish("restart", key="/tmp/spare")
    assert update() != 0
    said("the disks might not open again: not restarting")
    assert boot_id() == before and running() == installed
    worker.succeed("systemctl kill -s CONT unlock.service")
    box.succeed("systemctl reset-failed")

with subtest("signed with the spare key, restarted into, proved and kept"):
    restart_into_release()
    settled()
    assert running() == RELEASES["restart"]
    box.succeed("grep -F commonty.test=restart /proc/cmdline")
    assert state()["counter"] == n, state()
    box.wait_for_unit("systemd-bless-boot.service")


def stays_on_restart():
    assert running() == RELEASES["restart"], running()
    is_default("restart")


with subtest("unhealthy after the restart: tried twice, then the one before"):
    n = publish("restart-broken")
    restart_into_release()
    assert running() == RELEASES["restart-broken"]
    next_boot()
    assert running() == RELEASES["restart-broken"]
    next_boot()
    settled()
    stays_on_restart()
    assert n in state()["failed"], state()

for name in ["never-boots", "no-unlock", "hangs-early"]:
    with subtest(f"{name}: the box comes back by itself, and gives it one more chance"):
        n = publish(name)
        restart_into_release()
        settled()
        stays_on_restart()
        assert n not in state()["failed"], state()
        if name == "hangs-early":
            # the early boot armed the watchdog, which restarted it; the boot
            # after says so
            box.succeed("grep -qE '^(watchdog|crashed) ' /var/lib/commonty/watchdog/last")
        restart_into_release()
        settled()
        stays_on_restart()
        assert n in state()["failed"], state()
        assert update() == 0
        said(f"release {n} failed here before")

with subtest("an ordinary restart afterwards boots the kept release"):
    box.shutdown()
    box.start(allow_reboot=True)
    settled()
    stays_on_restart()
