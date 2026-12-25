
with subtest("back to the released one by a restart, and to the new one again"):
    for name in ["released", "restart"]:
        n = publish(name)
        restart_into_release()
        settled()
        assert running() == RELEASES[name], running()
        is_default(name)
        assert state()["counter"] == n, state()
