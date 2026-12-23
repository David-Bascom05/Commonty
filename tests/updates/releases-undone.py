# releases-switch's other half, run beside it: releases that are found unhealthy
# and undone, on a box that has kept one
with subtest("a signed release is kept, to go back to"):
    n = publish("good")
    assert update() == 0
    assert running() == RELEASES["good"]
    is_default("good")
    assert state()["counter"] == n and state()["trial"] is None, state()

for name, why in [
    ("broken", "commonty-disk-check.service is not running"),
    ("no-updater", "commonty-update.timer is not running"),
    ("no-ssh", "sshd.service is not running"),
    ("no-network", "no release can be fetched any more"),
]:
    with subtest(f"{name}: switched to, found unhealthy, undone"):
        n = publish(name)
        assert update() != 0
        said(why)
        assert running() == RELEASES["good"], running()
        is_default("good")
        assert n in state()["failed"], state()
        box.succeed("systemctl reset-failed")
        assert update() == 0
        said(f"release {n} failed here before")


with subtest("hangs once switched to: the watchdog restarts it into the one before"):
    n = publish("hangs")
    before = boot_id()
    box.execute("systemctl start --no-block commonty-update.service")
    next_boot()
    settled()
    assert boot_id() != before
    assert running() == RELEASES["good"], running()
    is_default("good")
    box.succeed("grep -q '^watchdog ' /var/lib/commonty/watchdog/last")
    said(f"release {n} did not stay: this is another system")
    assert n in state()["failed"], state()
    assert update() == 0
    said(f"release {n} failed here before")
