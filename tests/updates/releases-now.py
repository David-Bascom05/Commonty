# The admin's `commonty update` (docs/design/os.md, Update order and reboots):
# a release that needs a restart is taken now, outside the box's window, with
# every other step of an update kept
address = box.succeed("ip -4 -o addr show | grep -o '192.168.1.1[0-9][0-9]'").split()[0]


def update_now(more="--at-once"):
    """start `commonty update` on the laptop; it follows the box through its
    restarts while the test does the same"""
    laptop.succeed(
        "rm -f /tmp/now.log /tmp/now.done",
        # the driver's shell stops at a failure (set -e): its code is the result here
        f"(set +e; commonty update box --address {address} -i /etc/admin-key --repo /tmp/fleet --wait 15 {more} "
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
    """a box that is not a machine here is in the release's first wave too"""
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
    laptop.succeed("cp -r /tmp/release /tmp/rollback-target")

with subtest("a box whose rollout cannot be read is not hurried past it"):
    worker.succeed("systemctl stop alerts")
    n = publish("restart-broken", whole=with_first)
    before = boot_id()
    update_now()
    code, log = update_now_ended(timeout=120)
    assert code != 0, log
    assert f"release {n} waits: cannot tell how its rollout is" in log, log
    assert "commonty release --urgent" in log, log
    assert boot_id() == before and running() == RELEASES[windowed]
    worker.succeed("systemctl start alerts")
    worker.wait_for_open_port(8001)
    # This stand-in keeps objects in memory, unlike production Durable Objects.
    laptop.succeed("commonty alerts publish --repo /tmp/fleet --key /etc/admin-key")

with subtest("outside the window: the timer's update waits, `commonty update` does not"):
    n = publish("restart-broken")
    assert update() == 0
    said(f"release {n} waits for the restart window")
    assert running() == RELEASES[windowed]
    # the time is said, in the window, for those using the box
    said_at = int(box.succeed("cat /run/commonty-restart-at"))
    clock = int(box.succeed("date +%s"))
    assert said_at >= clock + 1700, (said_at, clock)
    zone = "env $(systemctl show -p Environment --value commonty-update.service)"
    said_hour = int(box.succeed(f"{zone} date --date=@{said_at} +%H"))
    assert said_hour == (0 if windowed == "window-0" else 12), said_hour

with subtest("asked for: half an hour ahead, and the box goes on by itself"):
    before = boot_id()
    update_now("")
    code, log = update_now_ended(timeout=120)
    assert code == 0, log
    assert f"release {n} restarts this box at" in log and "--at-once" in log, log
    asked_at = int(box.succeed("cat /run/commonty-restart-at"))
    clock = int(box.succeed("date +%s"))
    assert clock + 1500 <= asked_at <= clock + 1800, (asked_at, clock)
    # the timer's look keeps the time, and does not restart before it
    assert update() == 0
    assert int(box.succeed("cat /run/commonty-restart-at")) == asked_at
    assert boot_id() == before and running() == RELEASES[windowed]
    # the time come (said again as a few seconds ago), the timer's look restarts
    box.succeed(
        "t=$(( $(date +%s) - 5 )); echo $t > /run/commonty-restart-asked; echo $t > /run/commonty-restart-at"
    )
    restart_into_release()
    # tried twice, then the boot loader goes back
    next_boot()
    next_boot()
    settled()
    assert running() == RELEASES[windowed], running()
    assert n in state()["failed"], state()
    box.fail("test -e /run/commonty-restart-at")

with subtest("asked for at once: no wait, and it still goes back"):
    n = publish("restart-broken")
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

with subtest("signed rollback starts outside the window and preserves user data"):
    worker.succeed("mkdir -p /tmp/rollback-target /tmp/rollback-fleet/fleet")
    for name in ["release.json", "release.json.sig"]:
        data = laptop.succeed(f"base64 -w0 /tmp/rollback-target/{name}")
        worker.succeed(f"echo {data} | base64 -d > /tmp/rollback-target/{name}")
    config = {
        "releaseSources": ["http://127.0.0.1"],
        "releaseCaches": ["http://127.0.0.1", "http://127.0.0.1:5000"],
        "releaseKeys": [str(nix["adminPublicKey"])],
    }
    worker.succeed(
        f"echo {shlex.quote(json.dumps(config))} > /tmp/rollback-fleet/fleet/fleet.json",
        f"install -m600 {nix['adminKey']} /tmp/rollback-key",
        # the target was gated when it was first released: a rollback does
        # not ask GitHub again, so failing checks now do not stop it
        "echo failure > /tmp/github-checks",
        "commonty rollback --target /tmp/rollback-target --repo /tmp/rollback-fleet "
        "--key /tmp/rollback-key --out /tmp/rollback-files --no-upload --yes --compatible",
        "cp /tmp/rollback-files/release.json* /srv/release/",
        "echo success > /tmp/github-checks",
    )
    order = json.loads(worker.succeed("cat /srv/release/release.json"))
    assert order["counter"] == n + 1, order
    assert order["rollback"] == {"withdrawn": n, "target": on_windowed}, order
    box.succeed("echo retained > /data/rollback-test")
    before = boot_id()
    restart_into_release()
    settled()
    assert boot_id() != before
    assert running() == RELEASES[windowed], running()
    assert state()["counter"] == n + 1, state()
    assert n in state()["withdrawn"], state()
    assert box.succeed("cat /data/rollback-test").strip() == "retained"
    # An offline/stale source cannot undo the withdrawal or authorization.
    put()
    assert update() == 0
    assert state()["counter"] == n + 1 and running() == RELEASES[windowed]

with subtest("even a signed rollback cannot restore an older release trust configuration"):
    bad = json.loads(json.dumps(order))
    bad["counter"] = n + 2
    bad["rollback"]["withdrawn"] = n + 1
    bad["boxes"]["box"]["release_signers"] = "0" * 64
    worker.succeed(
        f"echo {shlex.quote(json.dumps(bad))} > /srv/release/release.json",
        "rm /srv/release/release.json.sig",
        "ssh-keygen -q -Y sign -n commonty-release -f /tmp/rollback-key /srv/release/release.json",
    )
    assert update() == 1
    said("rollback cannot change this box's release-signing trust")
    assert state()["counter"] == n + 1 and state()["authorized"] == n + 1, state()
    assert n + 1 not in state()["withdrawn"], state()
    assert running() == RELEASES[windowed]
