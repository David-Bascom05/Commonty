def unlocked_by(how):
    line = shlex.quote(f"unlock: unlocked ({how})")
    box.wait_until_succeeds(f"journalctl -b -o cat | grep -F {line}", timeout=60)


def power_cycle():
    box.crash()
    box.start(allow_reboot=True)


def waits_saying(machine, text):
    # searched whole: the driver's own wait reads a line a second, and falls
    # minutes behind a booting machine
    retry(lambda _: f"unlock: {text}" in machine.get_console_log(), 300)


def types_at_prompt(machine, text, answer):
    # typed at each question until the box answers it (`answer`, what it
    # says next). The asking agent drops what was typed before it opened the
    # line, and the prompt ends no line, so the driver cannot see it open;
    # the agent's own line about the query does end, at its start. A key
    # typed too early is lost, the question times out and is asked again:
    # typed again then, a little later each time, as a person would
    import time

    seen = len(machine.get_console_log())
    sent = seen
    delay = 0.5
    deadline = time.monotonic() + 300
    while time.monotonic() < deadline:
        log = machine.get_console_log()
        if f"unlock: {answer}" in log[seen:]:
            return
        query = log.find("Starting password query on /dev/ttyS0", sent)
        if query >= 0:
            time.sleep(delay)
            sent = query + 1
            machine.send_console(text + "\n")
            delay = min(delay * 2, 3)
        time.sleep(0.2)
    raise AssertionError(f"the box never answered the typed key with: {answer}")


def up():
    waits_saying(box, "unlocked (")
    box.connect()
    box.wait_for_unit("multi-user.target")


restore(box, worker, laptop)

laptop.succeed(f"cp {nix['recoveryKey']} /tmp/recovery-key")
disk_key = laptop.succeed(
    "commonty recover /tmp/fleet/fleet/recovery/box.age -i /tmp/recovery-key"
).strip()

with subtest("at home it restarts by itself, from both halves"):
    box.start(allow_reboot=True)
    up()
    unlocked_by("both halves")
    box.wait_until_succeeds("systemctl start commonty-enrol.service", timeout=120)

with subtest("an enrolment cut short after the key changed still opens"):
    # the pool is left naming a key file that only that run had
    box.succeed("zfs set keylocation=file:///run/commonty/gone tank/enc")
    power_cycle()
    up()
    unlocked_by("both halves")
    box.succeed("zfs set keylocation=file:///run/commonty/tank.key tank/enc")

with subtest("with the service unreachable it waits, then comes up by itself"):
    worker.succeed("systemctl kill -s STOP unlock.service")
    power_cycle()
    waits_saying(box, "the unlock service cannot be reached")
    worker.succeed("systemctl kill -s CONT unlock.service")
    up()
    unlocked_by("both halves")

with subtest("marked stolen it stays shut, and only its own disk key opens it"):
    admin(laptop, "stolen box")
    power_cycle()
    waits_saying(box, "the unlock service refused this box")
    types_at_prompt(box, "0" * 64, "that is not this box's disk key")
    types_at_prompt(box, disk_key, "unlocked (")
    up()
    unlocked_by("typed")
    assert "STOLEN" in admin(laptop, "status")
    admin(laptop, "found box")

with subtest("somewhere new it waits until approved"):
    # another house: a router the box has not seen, behind another address
    worker.succeed(
        "ip link set eth1 address 02:00:00:00:00:99",
        "echo 203.0.113.9 > /run/public-ip",
    )
    # the laptop forgets the router's old address, as it would in time
    laptop.succeed("ip neigh flush dev eth1")
    power_cycle()
    waits_saying(box, "this box started somewhere new")
    status = admin(laptop, "status")
    assert "WAITING: address new, router new, provider as at home" in status, status
    assert "203.0.113.9" not in status
    admin(laptop, "approve box")
    up()
    unlocked_by("both halves")
    box.shutdown()

with subtest("the service kept no address, router or provider"):
    # docs/design/addresses.md, Unlock: only keyed hashes under the box's place
    state = "/var/lib/unlock/state.json"
    worker.succeed(f"test -s {state}")
    worker.fail(f"grep -E '[0-9]{{1,3}}\\.[0-9]{{1,3}}\\.[0-9]{{1,3}}\\.[0-9]{{1,3}}' {state}")
    worker.fail(f"grep -iE '([0-9a-f]{{2}}:){{5}}[0-9a-f]{{2}}' {state}")
    worker.fail(f"grep -E '[\\\\]?\\\"(ip|mac|asn)[\\\\]?\\\"' {state}")

with subtest("the disks in another machine open for nobody"):
    for name in ["empty0.qcow2", "empty1.qcow2"]:
        shutil.copy(box.state_dir / name, thief.state_dir / name)
    thief.start(allow_reboot=True)
    waits_saying(thief, "the TPM will not open this box's half under this boot")
    assert "unlock: unlocked" not in thief.get_console_log()
    thief.crash()
