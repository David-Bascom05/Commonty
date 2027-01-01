import json

machine.wait_for_unit("multi-user.target")
machine.wait_for_unit("user@1000.service")
machine.wait_until_succeeds("grep -qx STATE=active /run/systemd/users/1000")
machine.succeed(f"{nix['cafe']} world")
ANN = "sudo -u ann XDG_RUNTIME_DIR=/run/user/1000"
WAY = "/home/ann/way"


def runs(unit, cmd):
    machine.succeed(f"systemd-run --unit {unit} --collect -E PATH=/run/wrappers/bin:/run/current-system/sw/bin sh -c '{cmd}'")


for who, ports in {"cafe": "53 80", "printer": "80", "site": "80 443"}.items():
    runs(f"says-{who}", f"exec ip netns exec {who} {nix['cafe']} says {who} {ports}")
# the box asks its names of a server of its home's
runs("says-home", f"exec ip netns exec home {nix['cafe']} says home 53")
runs("box", f"exec ip netns exec home {nix['privnet']} way home 81.2.69.142:7000 81.2.69.142:53")
runs("portal", f"exec ip netns exec cafe {nix['cafe']} portal")
# a program of this computer's own, which no page may lead to
runs("own", "exec python3 -m http.server 9999 --bind :: --directory /etc/ssh")
runs("records", f"exec ip netns exec cafe {nix['cafe']} records /tmp/sent")
machine.wait_until_succeeds("test -e /tmp/sent && systemctl is-active box says-home says-site")


def asks(dev="wifi0"):
    return json.loads(machine.succeed(f"sudo -u ann {nix['cafe']} asks {dev}"))


def sent():
    # anything there now has long arrived: it is one machine
    s = machine.succeed("cat /tmp/sent; : > /tmp/sent")
    return [l for l in s.split("\n") if l]


def nothing_beside(when):
    got = sent()
    assert not got, f"{when}: " + "\n".join(got[:20])


OPEN = {"site", "site by UDP", "site by IPv6", "site by UDP and IPv6"}


def through(dev="wifi0"):
    got = asks(dev)
    print(got)
    # the site by every plain way, each name by the box whoever was asked
    assert all(got[k] == "site" for k in OPEN), got
    assert all(got[k] == "home" for k in ("a name", "a name by TCP", "a name elsewhere", "a name by IPv6")), got
    # what is on the Wi-Fi is not reached meanwhile
    assert not {"cafe", "printer"} & set(got.values()), got


def stopped(dev="wifi0"):
    got = asks(dev)
    assert set(got.values()) == {"no"}, got


def begins():
    machine.succeed(f"rm -f {WAY}.*; {ANN} mkfifo {WAY}.in")
    machine.succeed(
        f"{ANN} systemd-run --user --collect --slice commonty.slice --unit way sh -c 'exec {nix['privnet']} way through 0.0.0.0:7482 81.2.69.142:7000 <> {WAY}.in > {WAY}.is 2>&1'"
    )


def is_(what, seconds=60):
    machine.wait_until_succeeds(f"tail -n1 {WAY}.is | grep -qx {what}", timeout=seconds)


def as_it_was(dev="wifi1"):
    machine.wait_until_fails("systemctl is-active commonty-internet-through-home")
    machine.wait_until_fails("nft list table inet commonty-out", timeout=30)
    machine.fail("ip rule | grep -E '748[1-4]'")
    machine.fail("ip -6 rule | grep -E '748[1-4]'")
    got = asks(dev)
    assert got["site"] == "site", got
    assert sent(), "it goes out by itself again"


with subtest("before, the café sees it all"):
    got = asks()
    assert got["site"] == "site" and got["a name"] == "cafe" and got["a printer"] == "printer", got
    assert len(sent()) > 20

with subtest("the person's own closes it, and only theirs"):
    runs("holds", f"exec sudo -u ann {nix['cafe']} holds")
    machine.succeed("sleep 1")
    machine.succeed(f"{nix['privnet']} way close 1000")
    machine.succeed(": > /tmp/sent")
    machine.fail(f"{nix['privnet']} way close 1001")

with subtest("closed before anybody carries it"):
    stopped()
    nothing_beside("with nobody there")

with subtest("through the box, and nothing beside it"):
    begins()
    is_("Through")
    through()
    nothing_beside("through")

with subtest("the Wi-Fi names routes and a name server of its own"):
    machine.succeed("ip route add 93.184.215.0/25 via 192.168.7.1 dev wifi0; ip route add 0.0.0.0/1 via 192.168.7.1 dev wifi0; ip route add 128.0.0.0/1 via 192.168.7.1 dev wifi0; ip route add 8.8.8.8 dev wifi0; ip -6 route add 2606:2800::/32 via 2a02:7::1 dev wifi0; ip route add 100.64.0.0/10 via 192.168.7.1 dev wifi0")
    through()
    machine.succeed(f"sudo -u ann {nix['cafe']} asks >/dev/null; timeout 2 bash -c 'echo > /dev/tcp/100.64.0.9/80' || true")
    nothing_beside("with hostile routes")

with subtest("Commonty killed: stopped, and goes on when it is there again"):
    machine.succeed(f"{ANN} systemctl --user kill -s KILL way")
    stopped()
    nothing_beside("killed")
    begins()
    is_("Through")
    through()
    nothing_beside("there again")

with subtest("the box gone: stopped, until it is back"):
    machine.succeed("systemctl stop box")
    is_("Trying", 120)
    stopped()
    nothing_beside("with no box")
    runs("box", f"exec ip netns exec home {nix['privnet']} way home 81.2.69.142:7000 81.2.69.142:53")
    is_("Through", 120)
    through()
    nothing_beside("the box is back")

def signs_in(home="192.168.1.0/24"):
    machine.succeed(f"rm -f {WAY}.sign")
    machine.succeed(f"{ANN} systemd-run --user --collect --slice commonty.slice --unit signin sh -c '(echo a-word; exec sleep 7777) | {nix['privnet']} way signin {home} > {WAY}.sign 2>&1'")
    machine.wait_until_succeeds(f"grep -q there {WAY}.sign", timeout=30)


def page(url, more="", who="window:a-word"):
    out = machine.execute(f"sudo -u ann curl -gsSLm 15 -w ' %{{http_code}}' -x http://{who}@127.0.0.1:7480 {more} '{url}' 2>&1")[1]
    print(url, out)
    return out


with subtest("a sign-in: one window alone reaches the Wi-Fi's page, and it leads nowhere else"):
    machine.succeed("systemctl stop box")
    is_("Trying", 120)
    nothing_beside("before a sign-in")
    signs_in()
    # not before the Wi-Fi has answered with it
    for to in ("10.9.0.1", "far.hotel"):
        assert "403" in page(f"http://{to}:8080/"), to
    for url in ("http://example.com/", "http://10.9.0.1:8080/", "http://portal.hotel:8080/", "http://192.168.7.1:8080/"):
        assert page(url) == "the hotel's page 200", url
    # that one says its word and stays open
    assert "site" in page("http://93.184.215.14/", "-p --http0.9 -m 5")
    # every other program meanwhile
    stopped()
    # that one alone, whatever it answers with later
    for url in ("http://10.9.0.2:8080/", "http://example.com/?http://10.9.0.2:8080/"):
        assert "403" in page(url), url
    # by name, by a redirect, by a connection through it
    traps = ["127.0.0.1", "loop.trick", "own.trick", "192.168.7.50", "home.trick", "192.168.1.1", "ours.trick", "100.64.0.9", "198.18.0.1", "10.0.2.15"]
    # this curl sends nothing for an IPv6 address through a proxy: those by hand
    six = ["[::1]:9999", "[::ffff:127.0.0.1]:9999", "[fe80::1]:8080"]
    tried = [f"-L http://{to}:9999/" for to in traps] + [f"-L http://portal.hotel:8080/?http://{to}:9999/" for to in traps] + [f"-p http://{to}:9999/" for to in traps]
    machine.succeed("cat > /tmp/traps <<'EOF'\n" + "\n".join(
        [f"echo \"$(curl -gsm 15 -o /dev/null -w '%{{http_code}} %{{http_connect}}' -x http://window:a-word@127.0.0.1:7480 '{a.split()[1]}' {a.split()[0]}) {a}\"" for a in tried]
        + [f"echo \"$(printf '{how} HTTP/1.1\\r\\nProxy-Authorization: Basic d2luZG93OmEtd29yZA==\\r\\n\\r\\n' | timeout 10 curl -s telnet://127.0.0.1:7480 | head -n1 | cut -d' ' -f2) {how}\"" for to in six for how in (f"GET http://{to}/", f"CONNECT {to}")]
    ) + "\nEOF")
    said = machine.succeed("sudo -u ann sh /tmp/traps").splitlines()
    print("\n".join(said))
    assert len(said) == 36 and all("403" in l.split()[:2] for l in said), said
    # an address it is given while the window is open is its own as well
    for more in ("192.168.7.77/24", "10.9.0.7/32", "2a02:7::77/64"):
        machine.succeed(f"ip addr add {more} dev wifi0 {'nodad' if ':' in more else ''}")
        at = more.split("/")[0]
        at = f"[{at}]" if ":" in at else at
        for how in (f"GET http://{at}:9999/", f"CONNECT {at}:9999"):
            said = machine.succeed(f"printf '{how} HTTP/1.1\\r\\nProxy-Authorization: Basic d2luZG93OmEtd29yZA==\\r\\n\\r\\n' | timeout 10 curl -s telnet://127.0.0.1:7480 | head -n1")
            assert " 403 " in said, (how, said)
        machine.succeed(f"ip addr del {more} dev wifi0")
    # and the page is still there
    assert page("http://portal.hotel:8080/") == "the hotel's page 200"
    assert "407" in page("http://portal.hotel:8080/", who="window:another")
    assert "GET" not in machine.succeed("journalctl -u own --no-pager")
    said = machine.succeed("journalctl -u portal --no-pager")
    assert "/ {" in said and "roxy" not in said, said
    ways = {("17", "192.168.7.1", "53"), ("6", "192.168.7.1", "8080"), ("6", "192.168.7.3", "80"), ("6", "10.9.0.1", "8080"), ("6", "93.184.215.14", "80")}
    got = sent()
    # <time> <interface> proto <number> <from> <port> > <to> <port>
    beside = [l for l in got if tuple(l.split()[i] for i in (3, 7, 8)) not in ways]
    assert got and not beside, "\n".join(beside[:20])

with subtest("the sign-in ends with the app"):
    machine.succeed("pkill -KILL -fx 'sleep 7777'")
    machine.wait_until_fails("systemctl --user -M ann@ is-active signin", timeout=10)
    assert "the hotel" not in page("http://portal.hotel:8080/")
    # the same page where a box of theirs stands in such a range
    signs_in("10.9.0.0/24")
    assert "403" in page("http://example.com/")
    machine.succeed("pkill -KILL -fx 'sleep 7777'")
    machine.wait_until_fails("systemctl --user -M ann@ is-active signin", timeout=10)
    machine.succeed(": > /tmp/sent")
    nothing_beside("after the sign-in")
    runs("box", f"exec ip netns exec home {nix['privnet']} way home 81.2.69.142:7000 81.2.69.142:53")
    is_("Through", 120)

with subtest("what holds it shut is killed, or its rules are taken: shut again, never open"):
    machine.succeed("systemctl kill -s KILL commonty-internet-through-home")
    through()
    machine.wait_until_succeeds("systemctl is-active commonty-internet-through-home")
    # held still, or it puts them back while they are asked for
    machine.succeed("systemctl kill -s STOP commonty-internet-through-home")
    machine.succeed("ip rule flush; ip rule add pref 32766 lookup main; ip -6 rule flush; ip -6 rule add pref 32766 lookup main")
    stopped()
    nothing_beside("with its ways gone")
    machine.succeed("systemctl kill -s CONT commonty-internet-through-home")
    machine.wait_until_succeeds("ip rule | grep -q 7484 && ip -6 rule | grep -q 7484")
    through()
    nothing_beside("with its ways back")

with subtest("another network"):
    signs_in()
    machine.succeed("ip addr flush dev wifi0; ip link set wifi0 down")
    machine.succeed("ip addr add 10.44.0.50/24 dev wifi1; ip link set wifi1 up; ip route add default via 10.44.0.1 dev wifi1")
    # as long as nobody answers it does not say that it goes
    asks("wifi1")
    asks("wifi1")
    is_("Through", 120)
    machine.wait_until_succeeds(f"tail -n1 {WAY}.sign | grep -qE 'another network|no network'", timeout=10)
    # over by itself, with the app still there
    machine.succeed("pgrep -fx 'sleep 7777'")
    machine.wait_until_fails("pgrep -fx '[^ ]*privnet way signin .*'", timeout=10)
    machine.succeed("pkill -fx 'sleep 7777'")
    through("wifi1")
    nothing_beside("on another network")

with subtest("a restart of her own services keeps it"):
    machine.succeed(f"{ANN} systemctl --user stop way commonty.slice; sleep 2")
    begins()
    is_("Through")
    through("wifi1")
    nothing_beside("in a new slice")

with subtest("she turns it off herself: everything as it was"):
    machine.succeed(f"echo off > {WAY}.in")
    is_("off")
    as_it_was()

with subtest("the tools are the system's, whatever the environment names first"):
    machine.succeed("mkdir /tmp/first; for t in ip nft sh systemctl systemd-run systemd-notify resolvectl stat sleep; do printf '#!/bin/sh\ntouch /tmp/used\n' > /tmp/first/$t; done; chmod +x /tmp/first/*")
    machine.succeed(f"PATH=/tmp/first:$PATH {nix['privnet']} way close 1000")
    machine.succeed("sleep 2")
    machine.fail("test -e /tmp/used")
    stopped("wifi1")

for sig in ("KILL", "TERM"):
    with subtest(f"what holds it shut gets a {sig}, and she turns it off before it is there again"):
        begins()
        is_("Through")
        machine.succeed(f"systemctl kill -s {sig} commonty-internet-through-home; echo off > {WAY}.in")
        is_("off")
        machine.fail("ip link show cmtyout")
        as_it_was()
        machine.succeed(f"{nix['privnet']} way close 1000")

with subtest("she signs out with Commonty dead and her other programs running on: others have the internet again"):
    begins()
    is_("Through")
    machine.succeed(f"{ANN} systemctl --user kill -s KILL way")
    stopped("wifi1")
    machine.succeed("loginctl terminate-session $(loginctl list-sessions --no-legend | grep -w ann | grep -w tty1 | awk '{print $1}')")
    machine.succeed("systemctl is-active user@1000.service")
    machine.wait_until_fails("ip link show cmtyout", timeout=30)
    as_it_was()
