import json


def signs_in(tty, who):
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
    s = told(who, "unlock")
    assert s["shown"]["offered"] and not s["up"], s
    port = told(who, "forward")["said"]
    # her box has heard that this device knows such records; from here on it
    # changes over by itself, at a sync
    for _ in range(10):
        s = told(who, "sync")
        if s["up"]:
            return s, port
        assert s["shown"]["why"] is None, s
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


try:
    machine.wait_for_unit("multi-user.target")
    machine.wait_for_file("/srv/box/ready", timeout=300)
    machine.succeed("test -c /dev/tpmrm0")

    with subtest("it changes over in her session, and stays when Commonty is locked and closed"):
        signs_in("1", "ann")
        assert not opens("ann")["up"]
        s, port = changes_over("ann")
        assert s["shown"]["started"] and not s["shown"]["untilRestart"], s
        reached(port)
        [pid] = service()
        # its own scope under her own systemd, not the login's or the app's
        uid = machine.succeed("id -u ann").strip()
        group = machine.succeed(f"cat /proc/{pid}/cgroup")
        assert f"user@{uid}.service" in group and "/commonty-network-" in group and ".scope" in group, group
        # and no more sockets to others in it
        assert "Seccomp:\t2" in machine.succeed(f"cat /proc/{pid}/status")
        machine.succeed("test -s /home/ann/app.network/network-key.alone")
        quits_and_stays("ann", port)

    with subtest("opened again it is the same, and killed it leaves it"):
        assert opens("ann")["up"] and service() == [pid]
        told("ann", "unlock")
        assert service() == [pid] and through(port)
        machine.succeed("pkill -9 -f '[s]ession the_app'")
        assert service() == [pid] and through(port)
        opens("ann")

    with subtest("signed out it is over"):
        signs_out("ann")
        assert not through(port)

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
        told("ann", "unlock")
        for _ in range(10):
            if told("ann", "sync")["up"]:
                break
        reached(port)
        signs_out("ann")

    with subtest("without a TPM the key is handed over at the start, and a sign-out ends it until an unlock"):
        signs_in("1", "ben")
        opens("ben")
        s, port = changes_over("ben")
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
        told("ben", "unlock")
        for _ in range(10):
            if told("ben", "sync")["up"]:
                break
        reached(port)
        told("ben", "lock")

    with subtest("the device removed while it is locked: over within minutes, for good"):
        machine.succeed("touch /srv/box/remove")
        machine.wait_until_fails("pgrep -f '[s]ession the_service'", timeout=400)
        assert not through(port)
finally:
    print(machine.execute("tail -n 60 /home/ann/log /home/ben/log; journalctl -b --no-pager -u attic -n 30")[1])
