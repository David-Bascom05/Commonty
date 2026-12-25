def signed():
    with subtest("a signed release is tried and kept, without a restart"):
        before = boot_id()
        n = publish("good")
        assert update() == 0
        assert running() == RELEASES["good"]
        is_default("good")
        assert state()["counter"] == n and state()["trial"] is None, state()
        assert boot_id() == before

    with subtest("a commit GitHub has not passed is not signed"):
        before = laptop.succeed("cat /tmp/release/release.json")
        for outcome in ["failure", "pending", "missing", "branch", "foreign", "off-main", "unprotected", "tag-main", "queue"]:
            laptop.succeed(f"echo {outcome} > /tmp/github-checks")
            refusal = publish("broken", refused=True)
            assert "Nothing is signed" in refusal, refusal
            assert laptop.succeed("cat /tmp/release/release.json") == before
        laptop.succeed("echo success > /tmp/github-checks")
        asked = laptop.succeed("cat /tmp/github-asked").split()
        assert hashlib.sha1(b"broken").hexdigest() in asked, asked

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

    with subtest("a boot entry that cannot be written: not said to be kept until it is"):
        n = publish("bad-service")
        box.succeed("mount -o remount,ro /boot")
        assert update() != 0
        assert state()["counter"] != n, state()
        assert update() != 0
        assert state()["counter"] != n and state()["trial"]["counter"] == n, state()
        box.succeed("mount -o remount,rw /boot", "systemctl reset-failed")
        assert update() == 0
        assert state()["counter"] == n and state()["trial"] is None, state()
        assert running() == RELEASES["bad-service"]
        is_default("bad-service")
        box.succeed("systemctl reset-failed")
        publish("good")
        assert update() == 0 and running() == RELEASES["good"]


def unhealthy():
    before = running()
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
            assert running() == before and default() == before, (running(), default())
            assert n in state()["failed"], state()
            box.succeed("systemctl reset-failed")
            assert update() == 0
            said(f"release {n} failed here before")


def hangs():
    with subtest("hangs once switched to: the watchdog restarts it into the one before"):
        n = publish("hangs")
        before, system = boot_id(), running()
        box.execute("systemctl start --no-block commonty-update.service")
        next_boot()
        settled()
        assert boot_id() != before
        assert running() == system and default() == system, (running(), default())
        box.succeed("grep -q '^watchdog ' /var/lib/commonty/watchdog/last")
        said(f"release {n} did not stay: this is another system")
        assert n in state()["failed"], state()
        assert update() == 0
        said(f"release {n} failed here before")


def public_already(system):
    """a stand-in for the public cache, which has everything in `system`"""
    worker.succeed(
        "mkdir -p /srv/release/upstream",
        f"for p in $(nix-store -qR {system}); do "
        'echo "NarHash: $(nix-store -q --hash $p)" '
        "> /srv/release/upstream/$(basename $p | cut -c1-32).narinfo; done",
    )


def flat():
    publish("good")
    assert update() == 0 and running() == RELEASES["good"]
    with subtest("a release made by `commonty release`, as flat files, is fetched and kept"):
        public_already(RELEASES["good"])
        fleet = {
            "releaseSources": ["http://127.0.0.1"],
            "releaseCaches": ["http://127.0.0.1", "http://127.0.0.1/upstream"],
            "releaseKeys": [str(nix["adminPublicKey"])],
        }
        worker.succeed(
            f"install -m 600 {nix['adminKey']} /tmp/admin-key",
            "mkdir -p /tmp/fleet/fleet && cd /tmp/fleet && git init -q",
            f"echo {shlex.quote(json.dumps(fleet))} > /tmp/fleet/fleet/fleet.json",
            "cd /tmp/fleet && git add fleet/fleet.json "
            "&& git -c user.name=t -c user.email=t@invalid commit -qm fleet",
        )
        worker.succeed(
            "commonty release --repo /tmp/fleet --key /tmp/admin-key --yes --no-upload "
            f"--out /tmp/flat --store-path box={RELEASES['flat']} >&2",
            timeout=300,
        )
        # GitHub was asked about the very commit released
        rev = worker.succeed("git -C /tmp/fleet rev-parse HEAD").strip()
        assert rev in worker.succeed("cat /tmp/github-asked").split()
        files = worker.succeed("ls /tmp/flat").split()
        # only what is not public already, and nothing in a folder
        packed = [f for f in files if f.endswith(".narinfo")]
        assert 0 < len(packed) < 60, files
        worker.succeed("cp /tmp/flat/* /srv/release/")
        # the ordinary cache is gone: the flat files are all there is
        worker.succeed("systemctl stop nix-serve.service nix-serve.socket || systemctl stop nix-serve.service")
        assert update() == 0, box.succeed("journalctl -u commonty-update -o cat | tail -20")
        assert running() == RELEASES["flat"], running()
        assert state()["counter"] == published["counter"], state()


run_parts({"signed": signed, "unhealthy": unhealthy, "hangs": hangs, "flat": flat})
