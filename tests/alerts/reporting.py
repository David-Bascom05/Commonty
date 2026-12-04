# An enrolled box reporting to the alerts service's own code (tests/alerts/alerts.nix)


def reporting():
    """the box up, named to the alerts service, and checked in with unlock"""
    restore(box, worker, laptop)
    worker.wait_for_unit("alerts.service")
    worker.wait_for_open_port(8001)
    box.start(allow_reboot=True)
    box.connect()
    box.wait_for_unit("multi-user.target")
    worker.succeed(
        f"install -m 600 {nix['adminKey']} /tmp/admin-key",
        "mkdir -p /tmp/fleet/fleet/boxes",
        "echo '{\"alertsUrl\": \"http://127.0.0.1:8001\", \"adminKeys\": []}' > /tmp/fleet/fleet/fleet.json",
    )
    key = laptop.succeed("cat /tmp/fleet/fleet/boxes/box.key").strip()
    worker.succeed(f"echo {shlex.quote(key)} > /tmp/fleet/fleet/boxes/box.key")
    worker.succeed("commonty alerts publish --repo /tmp/fleet --key /tmp/admin-key")
    box.wait_until_succeeds("systemctl start commonty-enrol.service", timeout=120)


def mail():
    return worker.succeed("cat /tmp/mailbox 2>/dev/null || true")


def report():
    # stamped to the second, and never taken unless newer than the last
    box.succeed("sleep 1.1", "systemctl start commonty-report.service")


def boot_id():
    return box.succeed("cat /proc/sys/kernel/random/boot_id").strip()
