import hashlib
import os
import select

STATE = "/var/lib/commonty/update/state.json"
published = {"counter": 0}
RELEASES = json.loads(str(nix["releases"]))


def publish(name, key="/etc/admin-key", change=None, whole=None, flags="", refused=False):
    """two builders say what they built; GitHub passed the commit; the admin
    checks and signs it"""
    for builder in ["a", "b"]:
        # a stand-in for the commit the release was built from
        rev = hashlib.sha1(name.encode()).hexdigest()
        build = json.loads(
            worker.succeed(f"commonty manifest --rev {rev} box={RELEASES[name]}")
        )
        if change:
            change(build["boxes"]["box"])
        if whole:
            whole(build)
        laptop.succeed(
            f"echo {shlex.quote(json.dumps(build))} > /tmp/build-{builder}.json"
        )
    number = published["counter"]
    previous = "--previous /tmp/release/release.json" if number else ""
    approve = (
        "commonty approve --build /tmp/build-a.json --build /tmp/build-b.json "
        f"{previous} --out /tmp/release --key {key} --yes --repo /tmp/fleet {flags}"
    )
    if refused:
        return laptop.fail(approve + " 2>&1")
    laptop.succeed(approve)
    published["counter"] += 1
    put()
    return number


def put():
    for name in ["release.json", "release.json.sig"]:
        data = laptop.succeed(f"base64 -w0 /tmp/release/{name}")
        worker.succeed(f"echo {data} | base64 -d > /srv/release/{name}")


def state():
    return json.loads(box.succeed(f"cat {STATE}"))


def running():
    return box.succeed("readlink -f /run/current-system").strip()


def default():
    return box.succeed("readlink -f /nix/var/nix/profiles/system").strip()


def is_default(name):
    assert default() == RELEASES[name], default()


def boot_id():
    return box.succeed("cat /proc/sys/kernel/random/boot_id")


def update():
    """run the updater to its end: 0 if it ended well. A switch can reload
    systemd under the command that started it, which then returns early"""
    box.execute("systemctl start commonty-update.service 2>&1")
    box.wait_until_succeeds(
        "systemctl show -p ActiveState --value commonty-update.service "
        "| grep -qxE 'inactive|failed'",
        timeout=300,
    )
    result = box.succeed("systemctl show -p Result --value commonty-update.service")
    return 0 if result.strip() == "success" else 1


def said(text):
    box.succeed(
        "journalctl -u commonty-update -u commonty-boot-check -o cat > /tmp/log "
        f"&& grep -F {shlex.quote(text)} /tmp/log"
    )


def restart_into_release():
    box.succeed("systemctl start --no-block commonty-update.service")
    next_boot()


def next_boot():
    """the next time the box gets as far as a running system"""
    box.connected = False
    # connect() itself would wait for ever for a box that never restarts
    assert select.select([box.shell], [], [], 180)[0], "the box did not restart"
    box.connect()


def settled():
    box.wait_for_unit("commonty-boot-check.service", timeout=300)
    # its own network can come later than that, where nothing was on trial. Any
    # answer will do: there may be no release yet
    box.wait_until_succeeds("curl -s -o /dev/null http://192.168.1.250/", timeout=120)


def run_parts(parts):
    """the test's independent cases: all, or the one this machine is for
    (`passthru.parts`, .github/vm-plan.py)"""
    assert list(parts) == json.loads(str(nix["parts"])), "the test's .nix lists other parts"
    for name in [os.environ["PART"]] if os.environ.get("PART") else parts:
        parts[name]()


restore(box, worker, laptop, boot=True)
worker.wait_for_unit("nginx.service")
worker.wait_for_open_port(5000)
worker.wait_for_unit("alerts.service")
worker.wait_for_open_port(8001)
# The enrolled fixture's laptop config predates the local alerts service.
fleet = json.loads(laptop.succeed(
    "if test -f /tmp/fleet/fleet/fleet.json; then cat /tmp/fleet/fleet/fleet.json; else echo '{}'; fi"
))
fleet["adminKeys"] = [str(nix["adminPublicKey"])]
fleet["alertsUrl"] = "http://192.168.1.250:8001"
laptop.succeed(f"echo {shlex.quote(json.dumps(fleet))} > /tmp/fleet/fleet/fleet.json")
laptop.succeed("commonty alerts publish --repo /tmp/fleet --key /etc/admin-key")
worker.succeed("mkdir -p /srv/release")
box.connect()
settled()
installed = running()

