import json


def signs_in(tty, who):
    # the screen of the login before is no answer
    machine.wait_until_succeeds(f"pgrep -f 'agetty.*tty{tty}'")
    machine.wait_until_tty_matches(tty, "login: ")
    machine.send_chars(f"{who}\n")
    machine.wait_until_tty_matches(tty, "Password: ")
    machine.send_chars(f"{who}\n")
    machine.wait_until_succeeds(f"loginctl list-sessions --no-legend | grep -w {who} | grep -w tty{tty}")
    uid = machine.succeed(f"id -u {who}").strip()
    machine.wait_for_unit(f"user@{uid}.service")


def opens(who):
    machine.succeed(f"rm -f /home/{who}/app/said")
    machine.send_chars("commonty-here &\n")
    return told(who, "look")


def told(who, what):
    # the app reads it when it has begun, however long that takes
    machine.wait_until_succeeds(f"test -p /home/{who}/app/ask")
    machine.succeed(f"rm -f /home/{who}/app/said")
    machine.succeed(f"timeout 60 sh -c 'echo {what} > /home/{who}/app/ask'")
    machine.wait_until_succeeds(f"test -e /home/{who}/app/said", timeout=300)
    s = json.loads(machine.succeed(f"cat /home/{who}/app/said"))
    print(f"{who}: {s}")
    assert s["told"] == what, s
    return s


def service():
    return machine.execute("pgrep -f '[s]ession the_service'")[1].split()


def through(port):
    ask = f"exec 3<>/dev/tcp/127.0.0.1/{port} && echo hello >&3 && timeout 5 head -c5 <&3"
    return machine.execute(f"bash -c '{ask}' 2>/dev/null")[1] == "hello"


def reached(port):
    machine.wait_until_succeeds(
        f"bash -c 'exec 3<>/dev/tcp/127.0.0.1/{port} && echo hello >&3 && timeout 5 head -c5 <&3' | grep -q hello",
        timeout=120,
    )


def changes_over(who):
    # by itself, at the unlock or at the next sync
    s = told(who, "unlock")
    for _ in range(10):
        assert s["shown"]["offered"] and s["shown"]["why"] is None, s
        if s["up"]:
            return s
        s = told(who, "sync")
    raise Exception(f"never: {s}")


def signs_out(who, lingers=False):
    told(who, "quit")
    machine.send_chars("exit\n")
    machine.wait_until_fails("pgrep -f '[s]ession the_service'", timeout=120)
    uid = machine.succeed(f"id -u {who}").strip()
    if lingers:
        machine.succeed(f"systemctl is-active user@{uid}.service")
    else:
        machine.wait_until_fails(f"systemctl is-active user@{uid}.service")


def quits_and_stays(who, port):
    told(who, "lock")
    assert through(port), "locked, it stays"
    told(who, "quit")
    machine.wait_until_fails("pgrep -f '[s]ession the_app'")
    assert through(port), "closed, it stays"


def noticed(what, seconds=90):
    machine.wait_until_succeeds(f"tail -n1 /home/ann/notices | grep -q '{what}'", timeout=seconds)


SITE = "sudo -u ben curl -sm 5 http://93.184.215.14/"


def goes(s=None):
    # it is said, and any program of this computer reaches a site by it
    for _ in range(30):
        s = s or told("ann", "look")
        if s["wayOut"] and s["wayOut"]["is"] == "through":
            break
        s = None
        machine.sleep(2)
    else:
        raise Exception("internet through home never went")
    assert machine.succeed(SITE) == "a site"


try:
    machine.wait_for_unit("multi-user.target")
    machine.wait_for_unit("site.service")
    machine.wait_for_file("/srv/box/ready", timeout=300)
    machine.succeed("test -c /dev/tpmrm0")

    with subtest("it changes over in her session, and stays when Commonty is locked and closed"):
        signs_in("1", "ann")
        assert not opens("ann")["up"]
        s = changes_over("ann")
        port = told("ann", "forward")["said"]
        assert s["shown"]["started"] and not s["shown"]["untilRestart"], s
        reached(port)
        [pid] = service()
        # its own scope under her own systemd, not the login's or the app's
        uid = machine.succeed("id -u ann").strip()
        group = machine.succeed(f"cat /proc/{pid}/cgroup")
        assert f"user@{uid}.service" in group and "/commonty-network-" in group and ".scope" in group, group
        # and no more sockets to others in it
        # (the first thread is the test program's own)
        limits = machine.succeed(f"cd /proc/{pid}/task; for t in *; do [ $t = {pid} ] || grep Seccomp: $t/status; done").split("\n")[:-1]
        assert len(limits) > 2 and set(limits) == {"Seccomp:\t2"}, limits
        machine.succeed("test -s /home/ann/app.network/network-key.alone")
        quits_and_stays("ann", port)

    with subtest("opened again it is the same, and killed it leaves it"):
        assert opens("ann")["up"] and service() == [pid]
        told("ann", "unlock")
        assert service() == [pid] and through(port)
        machine.succeed("pkill -9 -f '[s]ession the_app'")
        assert service() == [pid] and through(port)
        opens("ann")

    with subtest("internet through home: turned on it goes, locked and closed too"):
        machine.succeed("systemd-run --user -M ann@ --collect /run/current-system/sw/bin/a-desktop")
        machine.wait_until_succeeds("grep -q there /home/ann/notices")
        # an AppImage names folders of its own first: no tool is taken from there
        machine.succeed("mkdir /tmp/first; for t in id ip nft sh systemctl systemd-run; do printf '#!/bin/sh\\ntouch /tmp/used\\n' > /tmp/first/$t; done; chmod +x /tmp/first/*")
        told("ann", "unlock")
        machine.fail(SITE)
        s = told("ann", "out")
        assert s["said"] == "Ok(())", s
        machine.fail("test -e /tmp/used")
        goes()
        # the network that carries it is not turned off beside it
        s = told("ann", "off")
        assert "Turn that off first" in s["said"] and s["up"], s
        goes(told("ann", "lock"))
        told("ann", "quit")
        assert machine.succeed(SITE) == "a site"

    with subtest("with Commonty closed the desktop says once that the internet has stopped, and a press opens Commonty"):
        machine.succeed("systemctl stop attic")
        noticed("Internet is stopped: Your box at home does not answer.*Open Commonty")
        machine.fail(SITE)
        machine.fail("test -e /home/ann/opened")
        machine.succeed("pkill -USR1 -f '[a]-desktop.py'")
        machine.wait_until_succeeds("test -e /home/ann/opened", timeout=30)
        machine.succeed("sleep 15; [ $(grep -c stopped /home/ann/notices) = 1 ]")
        machine.succeed("systemctl start attic")
        noticed("taken", 180)
        assert machine.succeed(SITE) == "a site"

    with subtest("a sign-in to this Wi-Fi: only while the internet is stopped, over at a lock and once the box answers"):
        opens("ann")
        told("ann", "unlock")
        goes()
        assert "not stopped" in told("ann", "signin")["said"]
        # a Wi-Fi with a page and a name server of its own
        cafe = "ip netns exec cafe "
        machine.succeed(
            "ip netns add cafe; ip link add wifi0 type veth peer name lan netns cafe; ip -n cafe link set lo up; ip -n cafe addr add 192.168.7.1/24 dev lan; ip -n cafe link set lan up",
            "ip addr add 192.168.7.50/24 dev wifi0; ip link set wifi0 up; ip route add default via 192.168.7.1 dev wifi0 metric 1",
            f"systemd-run --unit cafe-names {cafe} {nix['cafe']} says cafe 53",
            f"systemd-run --unit cafe-page {cafe} {nix['cafe']} portal",
        )
        machine.succeed("systemctl stop attic")
        for ending in ("lock", "another sitting", "answers"):
            told("ann", "unlock")
            for _ in range(60):
                if told("ann", "look")["wayOut"]["is"] != "through":
                    break
                machine.sleep(1)
            if ending == "lock":
                # locked while it was being asked for: nothing opens
                machine.succeed("rm -f /home/ann/window")
                assert "locked" in told("ann", "signin late")["said"]
                machine.fail("pgrep -f '[s]ession the_signin'")
                machine.fail("test -e /home/ann/window")
            assert told("ann", "signin")["said"] == "Ok(())"
            # what passes its traffic on runs where the service does, held as it is
            machine.wait_until_succeeds("test $(wc -l < /home/ann/window) -ge 2", timeout=30)
            [refused, page] = machine.succeed("head -n2 /home/ann/window").splitlines()
            assert " 403 " in refused and " 200 " in page and page.endswith("the hotel's page"), (refused, page)
            [passes] = machine.succeed("pgrep -f '[s]ession the_signin'").split()
            assert "/commonty.slice/" in machine.succeed(f"cat /proc/{passes}/cgroup")
            assert "Seccomp:\t2" in machine.succeed(f"grep -h Seccomp: /proc/{passes}/task/*/status")
            machine.fail(SITE)
            if ending != "answers":
                told("ann", ending)
            else:
                machine.succeed("systemctl start attic")
            machine.wait_until_fails("pgrep -f '[s]ession the_signin'", timeout=180)
            machine.wait_until_fails("pgrep -f '[s]ession the_window'", timeout=30)
            assert ("told signed in" in machine.succeed("cat /home/ann/window")) == (ending == "answers")
        machine.succeed("systemctl stop cafe-names cafe-page; ip link del wifi0; ip netns del cafe")
        goes()
        told("ann", "lock")
        told("ann", "quit")

    with subtest("the service killed, the internet stops until the app has started it again"):
        machine.succeed(f"kill -9 {pid}")
        machine.fail(SITE)
        machine.succeed("ip link show cmtyout")
        s = opens("ann")
        told("ann", "unlock")
        goes()
        [pid] = service()

    with subtest("turned off while locked everything is as it was"):
        told("ann", "lock")
        s = told("ann", "in")
        assert s["said"] == "Ok(())" and s["wayOut"] is None and s["up"], s
        machine.wait_until_fails("systemctl is-active commonty-internet-through-home")
        machine.fail("ip link show cmtyout; nft list table inet commonty-out")
        machine.fail(SITE)

    with subtest("signed out with it on, others have this computer's own internet again"):
        told("ann", "unlock")
        told("ann", "out")
        goes()
        # the one that carries it is dead: said all the same
        told("ann", "quit")
        machine.succeed("pkill -9 -f '[s]ession the_service'")
        noticed("Internet through home is not running.*Open Commonty")
        opens("ann")
        told("ann", "unlock")
        goes()

    with subtest("signed out it is over"):
        signs_out("ann")
        assert not through(port)
        machine.wait_until_fails("ip link show cmtyout || nft list table inet commonty-out", timeout=60)

    with subtest("signed in again it is back before an unlock, by the key the TPM keeps"):
        signs_in("1", "ann")
        s = opens("ann")
        assert s["up"] and s["locked"], s
        reached(port)
        told("ann", "quit")

    with subtest("and after the computer was restarted"):
        machine.shutdown()
        machine.start()
        machine.wait_for_unit("attic.service")
        assert not service() and not through(port)
        signs_in("1", "ann")
        s = opens("ann")
        assert s["up"] and s["locked"], s
        reached(port)

    with subtest("turned off while locked it is over, its key with it, and on again at an unlock"):
        assert not told("ann", "off")["up"]
        assert not service() and not through(port)
        machine.fail("test -e /home/ann/app.network/network-key.alone")
        told("ann", "on")
        changes_over("ann")
        reached(port)
        signs_out("ann")

    with subtest("without a TPM the key is handed over at the start, and a sign-out ends it until an unlock"):
        signs_in("1", "ben")
        opens("ben")
        s = changes_over("ben")
        port = told("ben", "forward")["said"]
        assert s["shown"]["untilRestart"], s
        reached(port)
        machine.fail("test -e /home/ben/app.network/network-key.alone")
        quits_and_stays("ben", port)
        assert opens("ben")["up"]
        # told to let their programs run on after a sign-out: not this one
        machine.succeed("loginctl enable-linger ben")
        signs_out("ben", lingers=True)
        signs_in("1", "ben")
        assert not opens("ben")["up"] and not service()
        changes_over("ben")
        reached(port)
        told("ben", "lock")

    with subtest("the device removed while it is locked: over within minutes, for good"):
        machine.succeed("touch /srv/box/remove")
        machine.wait_until_fails("pgrep -f '[s]ession the_service'", timeout=400)
        assert not through(port)
finally:
    print(machine.execute("tail -n 60 /home/ann/log /home/ben/log; journalctl -b --no-pager -u attic -n 30")[1])
