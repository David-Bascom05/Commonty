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
    for thing in ["storage-user", "key", "key-by-proc", "environ", "state", "signal", "feed", "secret", "store"]:
        assert was[thing] == "reached", (thing, was)

with subtest("the git service reaches the store it serves from, and nothing else"):
    now = reach("git-reach")
    print(now)
    assert now["store"] == "reached", now
    for thing in ["storage-user", "state", "signal", "key", "key-by-proc", "environ", "feed", "attach", "secret"]:
        assert now[thing] == "refused", (thing, now)

with subtest("it still reads the store and answers"):
    box.succeed("curl -s -o /dev/null http://127.0.0.1:7490/api/v1/repos/ann/none")
    box.fail("journalctl -u commonty-git -o cat --no-pager | grep -iE 'denied|not permitted|not a box'")

with subtest("what it kept moved with it, and nothing is left where it was"):
    box.succeed("test \"$(cat /var/lib/git-served/kept-before)\" = kept")
    box.succeed("test \"$(stat -c %U /var/lib/git-served /var/lib/git-served/kept-before | sort -u)\" = commonty-git")
    box.fail("test -e /var/lib/git-before")

with subtest("a box that went back a release and came forward: its own files stay, the others go"):
    box.succeed("mkdir -m 700 /var/lib/git-before && echo old > /var/lib/git-before/kept-before && ln -s /etc /var/lib/git-before/link")
    box.succeed("echo newer > /var/lib/git-served/kept-before")
    box.systemctl("restart commonty-git-files commonty-git")
    box.wait_for_open_port(7490)
    box.succeed("test \"$(cat /var/lib/git-served/kept-before)\" = newer && test -e /etc/os-release")
    box.fail("test -e /var/lib/git-before")
