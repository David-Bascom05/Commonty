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


with subtest("what a device pushes into the box's store is cloned from it"):
    dev = "HOME=/root COMMONTY_STORAGE_DIR=/root/device"
    env = "HOME=/root COMMONTY_AGENT=/root/agent/agent.sock GIT_AUTHOR_NAME=Ann GIT_AUTHOR_EMAIL=ann@example.org GIT_COMMITTER_NAME=Ann GIT_COMMITTER_EMAIL=ann@example.org"
    box.succeed(f"{dev} commonty-storage init --name laptop")
    # through the retention socket, as every program of the box
    box.succeed(f"{dev} commonty-storage boxes add /data/storage --region r --home h --name box")
    box.succeed("(sleep infinity | commonty-test-agent serve /root/device ann /root/agent/agent.sock > /root/agent.log 2>&1 &)")
    box.wait_until_succeeds("grep -q ready /root/agent.log", timeout=60)
    owner = box.succeed("commonty-test-agent owner /root/device").strip()
    box.succeed(f"echo 'ann {owner}' > /var/lib/git-names")
    box.succeed("HOME=/root git lfs install --skip-repo")
    box.succeed(
        "mkdir -p /root/w && cd /root/w && git init -q -b main && git lfs track '*.bin'"
        " && echo one > README.md && head -c 3000000 /dev/urandom > data.bin"
        f" && git add -A && {env} git commit -q -m First"
        f" && git remote add origin commonty://ann/demo && {env} git push -q origin main"
    )
    url = "http://127.0.0.1:7490/ann/demo.git"
    box.sleep(5)
    box.fail(f"git clone -q {url} /tmp/early")
    box.succeed(f"{env} commonty-cli git public demo --yes")
    box.wait_until_succeeds("curl -sf http://127.0.0.1:7490/api/v1/repos/ann/demo", timeout=120)
    # by the site's name, as everybody does: the large file's link says it too
    box.wait_for_open_port(443)
    site = "https://git.commonty.org/ann/demo.git"
    box.succeed(f"cd /tmp && HOME=/root git clone -q {site} c")
    box.succeed("cmp /root/w/README.md /tmp/c/README.md && cmp /root/w/data.bin /tmp/c/data.bin")
    # a second push, taken in by itself
    second = box.succeed(f"cd /root/w && echo two >> README.md && {env} git commit -q -am Second && {env} git push -q origin main && git rev-parse HEAD").strip()
    box.wait_until_succeeds(f"git ls-remote {url} refs/heads/main | grep -q {second}", timeout=120)
    # nobody pushes through the service
    box.fail(f"cd /tmp/c && echo x > x && git add x && {env} git commit -q -m x && git push -q origin main")

with subtest("without the settings, the storage user's things are in reach"):
    was = reach("git-open")
    print(was)
    for thing in ["storage-user", "key", "key-by-proc", "environ", "state", "signal", "feed", "secret", "store", "store-read", "store-write", "store-delete"]:
        assert was[thing] == "reached", (thing, was)

with subtest("the git service reads the store it serves from, and reaches nothing else"):
    now = reach("git-reach")
    print(now)
    assert now["store"] == "reached" and now["store-read"] == "reached", now
    for thing in ["storage-user", "state", "signal", "key", "key-by-proc", "environ", "feed", "attach", "secret", "store-write", "store-delete"]:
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
    # and still serves what was pushed: its repositories moved or are made again
    box.wait_until_succeeds(f"git ls-remote {url} refs/heads/main | grep -q {second}", timeout=120)
