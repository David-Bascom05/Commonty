# There and back: boxes that hold a site go from this release to the one before,
# which knows no sites, and forward again. Nothing of the site is lost, by the
# older release's clean-up, repair and thinning either, the box's other
# services go on, and the site answers again without being put again. First both
# boxes at once, then one, while the other answers. A bucket has nothing on a
# box yet (core/buckets/src/store.rs), and jobs are tested in tests/ci.
PREVIEW = "pr-3--blog--ann.sites.example"
OLD = "/root/older"
was = {n: m.succeed("readlink -f /run/booted-system").strip() for n, m in boxes.items()}
new = {n: m.succeed("readlink -f /etc/next").strip() for n, m in boxes.items()}
saved: list[str] = []


def go(names, to):
    """These boxes run that release's system, as after its update or a return"""
    for n in names:
        # its exit says only that a unit of the other release did not go with it
        out = boxes[n].execute(f"{to[n]}/bin/switch-to-configuration test 2>&1")[1]
        assert boxes[n].succeed("readlink -f /run/current-system").strip() == to[n], out
        boxes[n].succeed("systemctl start commonty-storage")
    for n in names:
        boxes[n].wait_for_open_port(7480)
        healthy(n)
        if to is new:
            boxes[n].wait_for_unit("commonty-sites.service")
            boxes[n].wait_for_open_port(7495)
        else:
            # its name may still be listed: this test's users-here is ordered before it
            state = boxes[n].succeed("systemctl show -P ActiveState -P LoadState commonty-sites.service").split()
            assert sorted(state) == ["inactive", "not-found"], state


def rounds(n):
    since = boxes[n].succeed("systemctl show -P InvocationID commonty-storage").strip()
    said = boxes[n].execute(f"journalctl -u commonty-storage _SYSTEMD_INVOCATION_ID={since} -o cat --no-pager")[1]
    assert "public inventory pending" not in said, said
    return [line for line in said.splitlines() if line.startswith("repair (disk 0)")]


def healthy(n):
    failed = boxes[n].succeed("systemctl list-units --failed --no-legend 'commonty-*'").strip()
    assert not failed, failed


def cleaned(n):
    """Three rounds of the box since it started: each lets go of what waited too
    long and of public files no record names, then looks for what is missing"""
    end = time.time() + 240
    while len(rounds(n)) < 3:
        assert time.time() < end, boxes[n].execute("journalctl -u commonty-storage --no-pager | tail -30")[1]
        time.sleep(1)
    healthy(n)


def site_files(n):
    """Every file of the member's sites on a box, by name and content"""
    return set(boxes[n].succeed(f"cd /data/storage/o/{owner} && find sites -type f -exec sha256sum {{}} +").splitlines())


def answers(n):
    at = "http://127.0.0.1:7495/"
    return [boxes[n].succeed(f"curl -sf -m 5 -H 'Host: {h}' {at} | sha256sum").split()[0] for h in (HOST, PREVIEW)]


def save(name):
    laptop.succeed(f"head -c 400000 /dev/urandom > /root/{name}", f"commonty-storage put /root/{name} {name}", "commonty-storage sync")
    saved.append(name)


def all_read():
    for name in saved:
        laptop.succeed(f"rm -f /root/out && commonty-storage get {name} /root/out && cmp /root/{name} /root/out")
    laptop.succeed(f"rm -rf /root/again && cd /root && {env} git clone -q commonty://ann/blog again && git -C again fsck --full")
    head = "git rev-parse HEAD"
    assert laptop.succeed(f"cd /root/again && {head}") == laptop.succeed(f"cd /root/w && {head}")


with subtest("on the release before: files and a repository are stored"):
    save("one")
    first_page()
    # and a device of that release, whose clean-up runs further down
    device(OLD, "/etc/older/bin/commonty-storage")
    all_read()

with subtest("on this release: a site with two deployments and a preview answers"):
    go(boxes, new)
    set_up()
    build(1)
    push("the second page")
    build(2)
    laptop.succeed(f"cd /root/w && git switch -q -c change && echo 'a preview' > page.txt && {env} git commit -q -a -m preview")
    build(3, pull=3)
    laptop.succeed("cd /root/w && git switch -q main")
    for m in boxes.values():
        served(m, "the second page")
        m.wait_until_succeeds(f"curl -sf -m 5 -H 'Host: {PREVIEW}' http://127.0.0.1:7495/ | grep -q 'a preview'", timeout=60)
    page = answers("a1")
    assert page == answers("a2")
    whole = {n: site_files(n) for n in boxes}
    assert all(whole.values())
    all_read()

with subtest("back on the release before: its clean-up, repair and thinning take nothing of the site"):
    go(boxes, was)
    for n, m in boxes.items():
        # that release has a front door too, which knows no sites
        for host in (HOST, PREVIEW):
            said = m.execute(f"curl -s -m 5 -H 'Host: {host}' http://127.0.0.1:7495/")[1]
            assert "the second page" not in said and "a preview" not in said, said
        cleaned(n)
    laptop.succeed(*(f"COMMONTY_STORAGE_DIR={OLD} /etc/older/bin/commonty-storage {what}" for what in ("sync", "clean", "repair")))
    laptop.succeed("commonty-storage sync && commonty-storage clean && commonty-storage repair")
    for n in boxes:
        cleaned(n)
        assert site_files(n) == whole[n], whole[n] ^ site_files(n)
    all_read()

with subtest("still there: a file is saved and a commit pushed"):
    save("two")
    push("the third page")
    all_read()

with subtest("forward again: the site answers as before, nobody having put it again"):
    go(boxes, new)
    for n, m in boxes.items():
        served(m, "the second page")
        assert answers(n) == page
        assert site_files(n) == whole[n], whole[n] ^ site_files(n)
    all_read()
    build(4)
    for m in boxes.values():
        served(m, "the third page")

with subtest("one box alone goes back and comes again: the other answers all along"):
    page = answers("a2")
    whole = {n: site_files(n) for n in boxes}
    a2.succeed(
        "systemd-run --quiet --unit visitors -E PATH=/run/current-system/sw/bin bash -c "
        f"'while :; do curl -sf -m 5 -H \"Host: {HOST}\" http://127.0.0.1:7495/ | grep -q \"the third page\" && echo seen || echo missed; sleep 0.2; done'"
    )
    go(["a1"], was)
    cleaned("a1")
    save("three")
    assert site_files("a1") == whole["a1"], whole["a1"] ^ site_files("a1")
    go(["a1"], new)
    served(a1, "the third page")
    assert answers("a1") == answers("a2") == page
    a2.succeed("systemctl is-active visitors", "systemctl stop visitors")
    said = a2.succeed("journalctl -u visitors -o cat --no-pager").splitlines()
    assert "missed" not in said and said.count("seen") > 20, (said.count("missed"), said.count("seen"), said[-20:])
    all_read()

with subtest("this test sees a loss: a clean-up that takes the site's files is told from one that does not"):
    go(["a1"], was)
    victim = kept(a1)[0]
    a1.succeed(f"systemd-run --quiet --pipe --wait -p User=commonty-storage ask-store Delete o/{owner}/{victim}")
    assert site_files("a1") != whole["a1"]
