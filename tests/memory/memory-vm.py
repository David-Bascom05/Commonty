# Memory on an enrolled box: the ZFS cache capped, the software watchdog where
# the machine has none, and a runaway service killed by systemd-oomd under real
# pressure while the core runs on, restarted with backoff, left down and
# reported once it keeps being killed, and tried again
import re

reporting()

CORE = ["sshd.service", "systemd-journald.service", "systemd-oomd.service"]


def show(unit, prop):
    return box.succeed(f"systemctl show -p {prop} --value {unit}").strip()


with subtest("the ZFS cache is capped by the box's memory"):
    # 2 GiB: a sixteenth is below the floor of 256 MiB
    floor = str(256 << 20)
    assert box.succeed("cat /sys/module/zfs/parameters/zfs_arc_max").strip() == floor
    c_max = box.succeed("awk '$1 == \"c_max\" {print $3}' /proc/spl/kstat/zfs/arcstats").strip()
    assert c_max == floor, c_max
    box.succeed("journalctl -u commonty-arc -o cat | grep -F 'ZFS cache at most 256 MiB'")

with subtest("the chipset's watchdog is found and fed, and only it"):
    # QEMU's q35 machine has the Intel chipset's TCO timer
    assert box.succeed("cat /sys/class/watchdog/watchdog0/identity").strip() == "iTCO_wdt"
    assert box.succeed("cat /sys/class/watchdog/watchdog0/state").strip() == "active"
    box.fail("test -e /sys/class/watchdog/watchdog1")
    box.succeed("test \"$(systemctl show -p RuntimeWatchdogUSec --value)\" = 30s")

addr = box.succeed(
    "ip -4 -o addr show scope global | awk '{print $4}' | cut -d/ -f1 | grep '^192\\.168\\.1\\.1'"
).split()[0]
SSH = (
    "timeout 30 ssh -o BatchMode=yes -o StrictHostKeyChecking=no -o ConnectTimeout=10 "
    f"-i /etc/admin-key admin@{addr}"
)
laptop.wait_until_succeeds(f"{SSH} true", timeout=60)
# journald is restarted once at every boot, as the early boot hands over
core_pids = {u: (show(u, "MainPID"), show(u, "NRestarts")) for u in CORE}
report()
assert "needs a look" not in mail(), mail()

with subtest("a runaway service is killed by systemd-oomd, and ssh answers meanwhile"):
    assert show("commonty-hog.service", "Slice") == "commonty.slice"
    box.succeed("systemctl start commonty-hog.service")
    # real pressure: memory full and the box swapping
    box.wait_until_succeeds(
        "test $(awk '/^SwapTotal:/ {t = $2} /^SwapFree:/ {f = $2} END {print t - f}' /proc/meminfo) -gt 102400",
        timeout=180,
    )
    laptop.succeed(f"{SSH} true")
    box.wait_until_succeeds(
        "journalctl -u commonty-hog -o cat | grep -q 'systemd-oomd killed'", timeout=180
    )
    box.succeed("journalctl -u systemd-oomd -o cat | grep -q 'Marked /commonty.slice/commonty-hog.service for killing'")
    box.wait_until_succeeds(
        "journalctl -u commonty-hog -o cat | grep -qF \"Failed with result 'oom-kill'\"", timeout=30
    )
    laptop.succeed(f"{SSH} true")

with subtest("restarted with backoff, then left down; the core ran on throughout"):
    box.wait_until_succeeds(
        "test \"$(systemctl show -p Result --value commonty-hog)\" = start-limit-hit", timeout=600
    )
    hog_log = box.succeed("journalctl -u commonty-hog -o cat")
    kills = hog_log.count("Failed with result 'oom-kill'")
    assert kills >= 3, hog_log
    # the wait grows from 2 s to 10 s over five restarts (the test's own times)
    assert [show("commonty-hog.service", p) for p in ["RestartUSec", "RestartSteps", "RestartMaxDelayUSec"]] == [
        "2s",
        "5",
        "10s",
    ]
    for u, was in core_pids.items():
        assert (show(u, "MainPID"), show(u, "NRestarts")) == was, u
    box.succeed("systemctl is-active commonty-update.timer commonty-report.timer commonty-enrol.timer")
    box.fail("journalctl -o cat | grep -E 'Marked /(system|user).slice|Out of memory: Killed process .*(sshd|journald|commonty-agent)'")
    laptop.succeed(f"{SSH} true")

with subtest("the report says which service is down, how often it was killed, and what covers it"):
    report()
    said = mail()
    found = re.search(r"commonty-hog.service is down: it failed \d+ times in the last hour \((\d+) killed for memory\)", said)
    assert found and int(found.group(1)) >= 3, said
    assert "Meanwhile nothing: a test's runaway" in said, said
    assert "failed: commonty-hog" not in said, said

with subtest("tried again hourly, and well again once it runs"):
    box.succeed("systemctl start commonty-shed-retry.service")
    box.wait_until_succeeds("systemctl is-active commonty-hog.service", timeout=60)
    box.succeed("systemctl stop commonty-hog.service")
    report()
    # mailed, so said to be mended only once it stayed well for SETTLE
    # (tests/alerts/alerts.nix)
    assert "well again: shed" not in mail(), mail()
    box.succeed("sleep 16")
    report()
    assert "well again: shed" in mail(), mail()
