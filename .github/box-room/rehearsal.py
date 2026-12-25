# From the released system to the new one and back, twice over: each time by a
# restart into the other's kernel, with what the box's disks held read again
DISK, SYSTEM = "/disks/data0", "/data"


def versions():
    return box.succeed("uname -r; cat /sys/module/zfs/version").split()


# what each pool can do and does: a pool one system gave a new feature might
# not open under the other
def features():
    return box.succeed("zpool get -H -o name,property,value all | grep feature@ | sed 's/\\tactive$/\\ton/; s/\\tenabled$/\\ton/'")


def write(name):
    for at in (DISK, SYSTEM):
        box.succeed(
            f"mkdir -p {at}/{name}",
            f"for i in $(seq 40); do head -c $((i * 200000)) /dev/urandom > {at}/{name}/$i; done",
            f"cd {at} && find {name} -type f -exec sha256sum {{}} + > {at}/{name}.sums && sync",
        )


def read_again(names):
    for at in (DISK, SYSTEM):
        for name in names:
            box.succeed(f"cd {at} && sha256sum --quiet -c {name}.sums")
            assert box.succeed(f"find {at}/{name} -type f | wc -l").strip() == "40"
    for pool in ("tank", "data0"):
        box.succeed(f"zpool scrub -w {pool}")
        status = box.succeed(f"zpool status {pool}")
        assert "errors: No known data errors" in status and "with 0 errors" in status, status
    # what this boot has not in its cache
    box.succeed("zpool list -H -o name | grep -qx data0", "findmnt -rn /disks/data0")


with subtest("before: the released system, its disks written to"):
    assert box.succeed("zpool list -H -o name").split() == ["data0", "tank"]
    was, could = versions(), features()
    print("REHEARSAL released", was)
    write("released")
    read_again(["released"])

written = ["released"]
for turn, name in enumerate(["good", "released", "good", "released"]):
    with subtest(f"{turn}: a restart into {name}"):
        before = boot_id()
        n = publish(name)
        restart_into_release()
        settled()
        assert boot_id() != before and running() == RELEASES[name], running()
        is_default(name)
        assert state()["counter"] == n and state()["failed"] == [], state()
        now = versions()
        print("REHEARSAL", name, now)
        assert (now == was) == (name == "released"), (was, now)
        assert features() == could, features()
        read_again(written)
        written.append(f"turn-{turn}")
        write(written[-1])
        read_again(written[-1:])
        # nothing of the box itself failed under it
        assert box.succeed("systemctl list-units --failed --no-legend --plain") == ""
