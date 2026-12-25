laptop.succeed(
    f"cp {nix['spareKey']} /tmp/spare && chmod 600 /tmp/spare",
    # this old key format does not carry its public half
    f"echo {shlex.quote(str(nix['sparePublicKey']))} > /tmp/spare.pub",
)


def kernel(system):
    return box.succeed(f"ls {system}/kernel-modules/lib/modules").strip()


def stays_on(system):
    assert running() == system, running()
    assert default() == system, default()


def kept():
    with subtest("a box can run machines under its own kernel"):
        box.wait_until_succeeds("lsmod | grep -E '^kvm_(amd|intel) '", timeout=30)
        box.succeed("test -c /dev/kvm")

    with subtest("no restart while the disks could not be opened again"):
        before, ran = boot_id(), box.succeed("uname -r")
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
        # another kernel, and the box opened its disks under it by itself
        assert box.succeed("uname -r") != ran
        box.succeed("grep -F commonty.test=restart /proc/cmdline")
        assert state()["counter"] == n, state()
        box.wait_for_unit("systemd-bless-boot.service")

    with subtest("an ordinary restart afterwards boots the kept release"):
        box.shutdown()
        box.start(allow_reboot=True)
        settled()
        stays_on(RELEASES["restart"])


def unhealthy():
    with subtest("unhealthy after the restart: tried twice, then the one before"):
        before = running()
        n = publish("restart-broken")
        restart_into_release()
        assert running() == RELEASES["restart-broken"]
        next_boot()
        assert running() == RELEASES["restart-broken"]
        next_boot()
        settled()
        stays_on(before)
        assert n in state()["failed"], state()


def never_up(name):
    with subtest(f"{name}: the box comes back by itself, and gives it one more chance"):
        before, ran = running(), box.succeed("uname -r")
        n = publish(name)
        restart_into_release()
        settled()
        stays_on(before)
        # its disks open, and under its own kernel again
        assert box.succeed("uname -r") == ran
        if name == "hangs-early":
            assert kernel(RELEASES[name]) != ran.strip(), ran
        said(f"release {n} did not stay: this is another system")
        assert n not in state()["failed"], state()
        if name == "hangs-early":
            # the early boot armed the watchdog, which restarted it; the boot
            # after says so
            box.succeed("grep -qE '^(watchdog|crashed) ' /var/lib/commonty/watchdog/last")
    if name != "never-boots":
        # that chance is the updater's own (core/cli/src/shared/update.rs,
        # tests/updates/sim); what a machine adds to it is below, once
        return
    with subtest(f"{name}: its boot entry has its tries again, and then it has failed"):
        restart_into_release()
        settled()
        stays_on(before)
        assert n in state()["failed"], state()
        assert update() == 0
        said(f"release {n} failed here before")


run_parts({
    "kept": kept,
    "unhealthy": unhealthy,
    "never-boots": lambda: never_up("never-boots"),
    "no-unlock": lambda: never_up("no-unlock"),
    "hangs-early": lambda: never_up("hangs-early"),
})
