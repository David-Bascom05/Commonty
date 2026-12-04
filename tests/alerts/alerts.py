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
    assert count("box is well again") == 1, mail()

with subtest("a box that goes quiet is mailed as silent, and as back"):
    box.shutdown()
    worker.wait_until_succeeds("grep -q 'box is silent' /tmp/mailbox", timeout=120)
    box.start(allow_reboot=True)
    box.connect()
    box.wait_for_unit("multi-user.target")
    worker.wait_until_succeeds("grep -q 'reporting again' /tmp/mailbox", timeout=200)
