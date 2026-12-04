# The admin's `commonty update` (docs/design/os.md, Update order and reboots):
# a release that needs a restart is taken now, outside the box's window, with
# every other step of an update kept
address = box.succeed("ip -4 -o addr show | grep -o '192.168.1.1[0-9][0-9]'").split()[0]


def update_now():
    """start `commonty update` on the laptop; it follows the box through its
    restarts while the test does the same"""
    laptop.succeed(
        "rm -f /tmp/now.log /tmp/now.done",
        # the driver's shell stops at a failure (set -e): its code is the result here
        f"(set +e; commonty update box --address {address} -i /etc/admin-key --repo /tmp/fleet --wait 15 "
        "> /tmp/now.log 2>&1; echo $? > /tmp/now.done) >&2 &",
    )


def update_now_ended(timeout=900):
    try:
        laptop.wait_until_succeeds("test -s /tmp/now.done", timeout=timeout)
    except Exception:
        print(laptop.execute("cat /tmp/now.log; ps -ef")[1])
        raise
    code = int(laptop.succeed("cat /tmp/now.done"))
    return code, laptop.succeed("cat /tmp/now.log")


def with_first(build):
    """a box that is not a machine here goes before this one in the release's
    order: by name, both being of the same importance"""
    build["boxes"]["a"] = dict(build["boxes"]["box"])


with subtest("the box restarts only in a window that is closed now"):
    # the hour as the updater reads it, in the box's zone
    hour = int(
        box.succeed("env $(systemctl show -p Environment --value commonty-update.service) date +%H")
    )
    windowed = "window-0" if 1 <= hour <= 12 else "window-12"
    publish(windowed)
    assert update() == 0
    assert running() == RELEASES[windowed], running()
    on_windowed = state()["counter"]

with subtest("a box after others in the order is not hurried past them"):
    n = publish("restart-broken", whole=with_first)
    before = boot_id()
    update_now()
    code, log = update_now_ended(timeout=120)
    assert code != 0, log
    assert f"release {n} waits: cannot tell how the boxes before this one are" in log, log
    assert "commonty release --urgent" in log, log
    assert boot_id() == before and running() == RELEASES[windowed]

with subtest("outside the window: the timer's update waits, `commonty update` does not"):
    n = publish("restart-broken")
    assert update() == 0
    said(f"release {n} waits for the restart window")
    assert running() == RELEASES[windowed]
    update_now()
    # tried twice, then the boot loader goes back
    next_boot()
    next_boot()
    next_boot()
    settled()
    code, log = update_now_ended()
    assert code != 0, log
    assert f"restarting into release {n}" in log, log
    assert f"release {n} failed and was rolled back; it keeps release {on_windowed}" in log, log
    assert running() == RELEASES[windowed], running()
    is_default(windowed)
    assert n in state()["failed"], state()

with subtest("a good release: restarted into now, proved and kept"):
    n = publish("restart")
    update_now()
    next_boot()
    settled()
    code, log = update_now_ended()
    assert code == 0, log
    for line in [f"release {n}: downloading", f"restarting into release {n}",
                 f"release {n} is kept", f"back up on release {n}"]:
        assert line in log, log
    assert running() == RELEASES["restart"], running()
    box.succeed("grep -F commonty.test=restart /proc/cmdline")
    assert state()["counter"] == n, state()

with subtest("nothing newer: it says what the box keeps"):
    update_now()
    code, log = update_now_ended()
    assert code == 0 and f"box: on release {n}" in log, log
