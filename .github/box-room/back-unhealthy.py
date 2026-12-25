with subtest("the new release found unhealthy: back to the released one"):
    undone = publish("broken")
    assert update() != 0
    said("commonty-disk-check.service is not running")
    assert running() == installed, running()
    assert undone in state()["failed"], state()
    box.succeed("systemctl reset-failed")

