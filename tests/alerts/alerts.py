# An enrolled box reporting to the alerts service's own code: what mails go out
restore(box, worker, laptop)
worker.wait_for_unit("alerts.service")
worker.wait_for_open_port(8001)
box.start(allow_reboot=True)
box.connect()
box.wait_for_unit("multi-user.target")


def mail():
    return worker.succeed("cat /tmp/mailbox 2>/dev/null || true")


def report():
    # a report is stamped to the second, and the service never takes one no
    # newer than the last: a real box reports minutes apart
    box.succeed("sleep 1.1", "systemctl start commonty-report.service")


def settled():
    # a mailed check is said to be mended only once it stayed well for SETTLE
    # (alerts.nix): one report that sees it well, then another past that
    report()
    box.succeed("sleep 16")
    report()


def count(subject):
    return sum(subject in json.loads(line)["subject"] for line in mail().splitlines())


with subtest("the admin names the boxes, and the box's reports are taken"):
    worker.succeed(
        f"install -m 600 {nix['adminKey']} /tmp/admin-key",
        "mkdir -p /tmp/fleet/fleet/boxes",
        "echo '{\"alertsUrl\": \"http://127.0.0.1:8001\", \"adminKeys\": []}' > /tmp/fleet/fleet/fleet.json",
    )
    key = laptop.succeed("cat /tmp/fleet/fleet/boxes/box.key").strip()
    worker.succeed(f"echo {shlex.quote(key)} > /tmp/fleet/fleet/boxes/box.key")
    worker.succeed("commonty alerts publish --repo /tmp/fleet --key /tmp/admin-key")
    # the box checks in with the unlock service as it would on its own
    box.wait_until_succeeds("systemctl start commonty-enrol.service", timeout=120)
    report()
    status = worker.succeed("commonty alerts status --repo /tmp/fleet --key /tmp/admin-key")
    assert status.strip() == "box  well", status + mail()
    assert mail() == "", mail()

with subtest("a failed service is mailed once, and its mending once"):
    box.execute("systemd-run --unit=broken-thing --property=Type=oneshot false")
    report()
    report()
    assert count("box needs a look") == 1, mail()
    assert "broken-thing.service" in mail(), mail()
    box.succeed("systemctl reset-failed")
    report()
    assert count("box is well again") == 0, mail()
    settled()
    assert count("box is well again") == 1, mail()

with subtest("a unit that keeps restarting is mailed, and when it stops"):
    box.succeed(
        "systemd-run --unit=flappy --collect -p Restart=always -p RestartSec=2 /bin/sh -c 'sleep 1; exit 1'"
    )
    report()
    box.wait_until_succeeds("test $(systemctl show -p NRestarts --value flappy) -ge 4", timeout=60)
    report()
    assert count("box needs a look") == 2, mail()
    assert "keeps restarting: flappy.service" in mail(), mail()
    box.succeed("systemctl stop flappy")
    report()
    assert "well again: restarting" not in mail(), mail()
    settled()
    assert "well again: restarting" in mail(), mail()

with subtest("waiting at boot to unlock is mailed as that, not as silence"):
    worker.succeed("systemctl kill -s STOP unlock.service")
    box.crash()
    box.start(allow_reboot=True)
    worker.wait_until_succeeds(
        "grep -q 'unlock-wait: waiting at boot to unlock: the unlock service cannot be reached' /tmp/mailbox",
        timeout=300,
    )
    worker.succeed("systemctl kill -s CONT unlock.service")
    box.connect()
    box.wait_for_unit("multi-user.target")
    box.wait_until_succeeds("systemctl start commonty-enrol.service", timeout=120)
    settled()
    assert "well again: unlock-wait" in mail(), mail()

with subtest("a box that goes quiet is mailed as silent, and as back"):
    box.shutdown()
    worker.wait_until_succeeds("grep -q 'box is silent' /tmp/mailbox", timeout=120)
    box.start(allow_reboot=True)
    box.connect()
    box.wait_for_unit("multi-user.target")
    worker.wait_until_succeeds("grep -q 'reporting again' /tmp/mailbox", timeout=200)
