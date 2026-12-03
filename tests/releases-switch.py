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

