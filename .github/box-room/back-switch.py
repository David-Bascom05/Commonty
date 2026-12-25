with subtest("back to the released one, and to the new one again"):
    for name in ["released", "good"]:
        publish(name)
        assert update() == 0, box.succeed("journalctl -u commonty-update -o cat | tail -30")
        assert running() == RELEASES[name], running()
        is_default(name)

