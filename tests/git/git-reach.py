box.start()
box.wait_for_unit("commonty-storage.service")
box.wait_for_unit("commonty-git.service")
box.wait_for_open_port(7490)
box.wait_until_succeeds("test -S /run/commonty-feed/sock && test -S /run/commonty-retention/store.sock", timeout=60)
box.succeed("systemctl show -p MainPID --value commonty-storage > /run/storage-pid")


def reach(unit):
    box.succeed(f"systemctl start {unit}")
    lines = box.succeed(f"journalctl -u {unit} -o cat --no-pager").splitlines()
    return dict(line.split(": ") for line in lines if line.endswith((": reached", ": refused")))


with subtest("without the settings, the storage user's things are in reach"):
    was = reach("git-open")
    print(was)
    for thing in ["user", "key", "key-by-proc", "environ", "feed", "secret", "store"]:
        assert was[thing] == "reached", (thing, was)

with subtest("the git service reaches the store it serves from, and nothing else"):
    now = reach("git-reach")
    print(now)
    assert now["user"] == "reached" and now["store"] == "reached", now
    for thing in ["key", "key-by-proc", "environ", "feed", "attach", "secret"]:
        assert now[thing] == "refused", (thing, now)

with subtest("it still reads the store and answers"):
    box.succeed("curl -s -o /dev/null http://127.0.0.1:7490/api/v1/repos/ann/none")
    box.fail("journalctl -u commonty-git -o cat --no-pager | grep -iE 'denied|not permitted|not a box'")
