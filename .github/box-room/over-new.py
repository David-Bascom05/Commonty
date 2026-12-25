with subtest("the box runs the new release: the computer runs on, untouched"):
    assert of_unit("Slice") == "system.slice", of_unit("Slice")
    internet.succeed(ssh("echo kept > /home/dana/keep && sudo touch /run/same-boot && sync"))
    pid = of_unit("MainPID")
    compute("")
    assert OLD not in of_unit("ExecStart", "commonty-compute.service")
    # its first look at what the owners left running
    time.sleep(20)
    assert of_unit("MainPID") == pid and of_unit("Slice") == "system.slice"
    internet.succeed(ssh("test -e /run/same-boot"))
    assert order(dict(do="save-now", id=ID))["save"] == 1

with subtest("the box started again: it comes back by itself, in the new slice, with its files"):
    # what a boot finds: no unit, an empty /run, the record of what ran
    box.succeed(
        "systemctl stop commonty-compute.service",
        f"systemctl stop {UNIT}",
        "mkdir /run/before && mv /run/commonty-compute/* /run/before/",
        "systemctl start commonty-compute.service",
    )
    box.wait_until_succeeds(f"systemctl is-active {UNIT}", timeout=120)
    assert of_unit("Slice") == "commonty-computers.slice", of_unit("Slice")
    assert of_unit("OOMScoreAdjust") == "600"
    booted()
    internet.fail(ssh("test -e /run/same-boot"))
    internet.succeed(ssh("test \"$(cat /home/dana/keep)\" = kept"))

with subtest("and stopped and started by its owner"):
    order(dict(do="stop", id=ID))
    order(dict(do="start", id=ID))
    booted()
    assert of_unit("Slice") == "commonty-computers.slice", of_unit("Slice")
