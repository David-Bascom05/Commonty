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


def types_at_prompt(machine, text):
    # only once the next question is open: the asking agent drops what was
    # typed before it opened the line, and the box can take a while between
    # saying why it waits and asking (it reports the wait first). The prompt
    # ends no line, and the driver reads whole lines: it would see the prompt
    # only when the box gives up on it and asks again, and the key typed then
    # was lost. The agent's own line about the query does end, at its start
    seen = len(machine.get_console_log())
    retry(lambda _: "Starting password query on /dev/ttyS0" in machine.get_console_log()[seen:], 300)
    # the agent opens the line just after it says so; the box asks again
    # only after five seconds
    __import__("time").sleep(1)
    machine.send_console(text + "\n")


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
    types_at_prompt(box, "0" * 64)
    waits_saying(box, "that is not this box's disk key")
    types_at_prompt(box, disk_key)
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
    assert "WAITING at 203.0.113.9" in admin(laptop, "status")
    admin(laptop, "approve box")
    up()
    unlocked_by("both halves")
    box.shutdown()

with subtest("the disks in another machine open for nobody"):
    for name in ["empty0.qcow2", "empty1.qcow2"]:
        shutil.copy(box.state_dir / name, thief.state_dir / name)
    thief.start(allow_reboot=True)
    waits_saying(thief, "the TPM will not sign under this boot")
    assert "unlock: unlocked" not in thief.get_console_log()
    thief.crash()
