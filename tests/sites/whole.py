# A site from a push to being taken down: set up on the laptop, built by the
# commands its workflow names, on both of the member's boxes, there when one of
# them is off, changed by the next push, and gone from both boxes when it is
# taken down, with the repository left as it was. The job that runs a workflow
# in a VM is tested in tests/ci; here its steps run on the laptop.
for m in boxes.values():
    m.wait_for_open_port(7495)
    m.wait_for_unit("commonty-sites.service")

began = time.time()
with subtest("a push, a site made from it, its build, and both boxes answer"):
    before = first_page()
    set_up()
    build(1)
    for m in boxes.values():
        served(m, "the first page")
        assert kept(m)
    assert "404" in a1.succeed("curl -s -o /dev/null -w '%{http_code}' -H 'Host: none--ann.sites.example' http://127.0.0.1:7495/")

with subtest("the program strangers talk to may read the store and change nothing in it"):
    for m in boxes.values():
        asked = "systemd-run --quiet --pipe --wait -p User=commonty-sites -p SupplementaryGroups=commonty-storage -p PrivateUsers=yes ask-store"
        some = kept(m)[0].removeprefix("./")
        name = f"o/{owner}/{some}"
        assert "permission" in m.succeed(f"{asked} Delete {name}")
        assert "permission" in m.succeed(f"{asked} Put {name}")
        assert "true" in m.succeed(f"{asked} Exists {name}")

with subtest("the program strangers talk to reaches the users service, and nothing else of the box or its home"):
    as_sites = "setpriv --reuid=commonty-sites --regid=commonty-sites --clear-groups"
    asked = f"{as_sites} curl -s -o /dev/null -m 3"
    for m, other in ((a1, "a2"), (a2, "a1")):
        m.succeed(f"{asked} http://127.0.0.1:8788/")
        # and finds it by its name, asking no resolver itself (nscd does)
        m.succeed(f"{asked} http://users.test:8788/")
        # the front door, the storage service here and on the box beside, the
        # users service by its address in the house: whether a connection
        # opens, as the storage service answers no HTTP
        for at in ("127.0.0.1/7495", "127.0.0.1/7480", f"{about[other]['ip']}/7480", "10.1.0.100/8788"):
            opens = f"timeout 3 bash -c 'exec 3<>/dev/tcp/{at}'"
            m.succeed(opens)
            m.fail(f"{as_sites} {opens}")

with subtest("one box is off: a visitor sees the site as before, and the box has it when it is back"):
    a1.succeed("systemctl stop commonty-sites commonty-storage")
    a1.fail("curl -s -m 5 http://127.0.0.1:7495/")
    for _ in range(5):
        assert visit(a2).strip() == "the first page"
    a1.succeed("systemctl start commonty-storage commonty-sites")
    served(a1, "the first page")

with subtest("20,000 visitors who ask nothing: the member's save goes on, and a visitor after them is served"):
    began_idle = time.time()
    for m in boxes.values():
        m.succeed("systemd-run --quiet --unit idle -p LimitNOFILE=30000 hold-open 20000 7498")
        m.wait_until_succeeds("journalctl -u idle | grep -q held", timeout=60)
    laptop.succeed("head -c 3000000 /dev/urandom > /root/saved && timeout 60 commonty-storage put /root/saved saved && timeout 60 commonty-storage sync")
    for m in boxes.values():
        pid = m.succeed("systemctl show -P MainPID commonty-storage").strip()
        assert int(m.succeed(f"ls /proc/{pid}/fd | wc -l")) < 4000
        m.succeed("systemctl is-active commonty-storage commonty-sites")
        # by the door they are not at
        assert visit(m).strip() == "the first page"
        m.succeed("systemctl stop idle")
        m.wait_until_succeeds(f"curl -sf -m 5 -H 'Host: {HOST}' http://127.0.0.1:7498/ | grep -q 'the first page'", timeout=60)
    print(f"with them there: {time.time() - began_idle:.0f} s")

with subtest("the next push replaces the page"):
    push("the second page")
    build(2)
    for m in boxes.values():
        served(m, "the second page")

with subtest("an admin suspends it: gone within the minute from both boxes, also from one that was off when the order came"):
    order = "commonty-storage public {} blog--ann --key /etc/admin-key --fleet /etc/fleet.json"
    gone = f"curl -s -o /dev/null -w '%{{http_code}}' -H 'Host: {HOST}' http://127.0.0.1:7495/ | grep -q 451"
    a2.succeed("systemctl stop commonty-sites commonty-storage")
    laptop.succeed(order.format("suspend") + " --full")
    a1.wait_until_succeeds(gone, timeout=30)
    a2.succeed("systemctl start commonty-storage commonty-sites")
    a2.wait_for_open_port(7495)
    a2.wait_until_succeeds(gone, timeout=40)
    a1.succeed(gone)
    assert "blog--ann" in laptop.succeed("commonty-storage public suspended --fleet /etc/fleet.json")
    laptop.succeed(order.format("lift"))
    for m in boxes.values():
        served(m, "the second page")

with subtest("taken down, no box keeps a file of it and the repository is whole"):
    laptop.succeed(f"{env} commonty-cli site remove blog")
    assert laptop.succeed(f"commonty-test-agent show {STORE} blog").strip() == "no site"
    for n, m in boxes.items():
        assert not kept(m), kept(m)
        m.wait_until_succeeds(f"curl -s -o /dev/null -w '%{{http_code}}' -H 'Host: {HOST}' http://127.0.0.1:7495/ | grep -q 404", timeout=60)
        assert repository(m) == before[n], repository(m) - before[n]
    assert "has no site" in laptop.succeed(f"{env} commonty-cli site show blog")
    laptop.succeed(f"cd /root && {env} git clone -q commonty://ann/blog again")
    laptop.succeed("cd /root/again && git fsck --full && grep -q 'the second page' page.txt")
    head = "git rev-parse HEAD"
    assert laptop.succeed(f"cd /root/again && {head}") == laptop.succeed(f"cd /root/w && {head}")
print(f"from the first push to the end: {time.time() - began:.0f} s")
