import hashlib

STATE = "/var/lib/commonty/update/state.json"
published = {"counter": 0}
RELEASES = json.loads(str(nix["releases"]))


def publish(name, key="/etc/admin-key", change=None):
    """two builders say what they built; the admin checks and signs it"""
    for builder in ["a", "b"]:
        # a stand-in for the commit the release was built from
        rev = hashlib.sha1(name.encode()).hexdigest()
        build = json.loads(
            worker.succeed(f"commonty manifest --rev {rev} box={RELEASES[name]}")
        )
        if change:
            change(build["boxes"]["box"])
        laptop.succeed(
            f"echo {shlex.quote(json.dumps(build))} > /tmp/build-{builder}.json"
        )
    previous = "--previous /tmp/release/release.json" if published["counter"] else ""
    laptop.succeed(
        "commonty approve --build /tmp/build-a.json --build /tmp/build-b.json "
        f"{previous} --out /tmp/release --key {key} --yes --repo /tmp/fleet"
    )
    published["counter"] += 1
    put()
    return published["counter"]


def put():
    for name in ["release.json", "release.json.sig"]:
        data = laptop.succeed(f"base64 -w0 /tmp/release/{name}")
        worker.succeed(f"echo {data} | base64 -d > /srv/release/{name}")


def state():
    return json.loads(box.succeed(f"cat {STATE}"))


def running():
    return box.succeed("readlink -f /run/current-system").strip()


def is_default(name):
    target = box.succeed("readlink -f /nix/var/nix/profiles/system").strip()
    assert target == RELEASES[name], target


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
    box.connect()


def settled():
    box.wait_for_unit("commonty-boot-check.service", timeout=300)
    # its own network can come later than that, where nothing was on trial
    box.wait_until_succeeds("curl -sf http://192.168.1.250/release.json", timeout=120)


worker.start()
worker.wait_for_unit("unlock.service")
worker.wait_for_unit("dnsmasq.service")
worker.wait_for_unit("nginx.service")
worker.wait_for_open_port(5000)
worker.succeed("mkdir -p /srv/release")
ready(laptop, installer)
install(laptop, installer)
move_to(installer, box)
first_boot(box)
enrol(laptop, worker, box)

with subtest("a signed release is tried and kept, without a restart"):
    before = boot_id()
    n = publish("good")
    assert update() == 0
    assert running() == RELEASES["good"]
    is_default("good")
    assert state()["counter"] == n and state()["trial"] is None, state()
    assert boot_id() == before

with subtest("a release no release key signed is refused"):
    laptop.succeed("ssh-keygen -q -t ed25519 -N '' -f /tmp/stranger")
    publish("broken", key="/tmp/stranger")
    update()
    said("not signed by a release key")
    assert running() == RELEASES["good"]
    assert state()["failed"] == [], state()

with subtest("what arrives must be what was signed"):
    publish("restart", change=lambda s: s.update(closure="0" * 64))
    assert update() != 0
    said("what arrived is not what was signed")
    assert running() == RELEASES["good"]
    box.succeed("systemctl reset-failed commonty-update.service")

with subtest("an older release is ignored"):
    laptop.succeed("cp -r /tmp/release /tmp/newest")
    current = published["counter"]
    published["counter"] = 0
    publish("broken")
    assert update() == 0
    assert running() == RELEASES["good"]
    laptop.succeed("cp /tmp/newest/release.json /tmp/newest/release.json.sig /tmp/release/")
    published["counter"] = current

with subtest("a broken service is noted, and the release kept"):
    publish("bad-service")
    assert update() == 0
    assert running() == RELEASES["bad-service"]
    is_default("bad-service")
    said("note: failed under this release: some-service.service")
    box.succeed("systemctl reset-failed")
    publish("good")
    assert update() == 0 and running() == RELEASES["good"]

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
    assert boot_id() == before and running() == RELEASES["good"]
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

for name in ["never-boots", "no-unlock"]:
    with subtest(f"{name}: the box comes back by itself, and gives it one more chance"):
        n = publish(name)
        restart_into_release()
        settled()
        stays_on_restart()
        assert n not in state()["failed"], state()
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
