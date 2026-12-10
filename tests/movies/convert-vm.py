import re

box.wait_for_unit("commonty-movies.service")
box.wait_until_succeeds("test -S /run/commonty-movies/convert.sock")
out = "/var/lib/movies-test"
sock = "/run/commonty-movies/convert.sock"

with subtest("the service runs as its own user, contained"):
    show = box.succeed("systemctl show commonty-movies -p User -p ProtectProc -p ProtectSystem -p NoNewPrivileges -p PrivateTmp -p IPAddressDeny")
    for want in ("User=commonty-movies", "ProtectProc=invisible", "ProtectSystem=strict", "NoNewPrivileges=yes", "PrivateTmp=yes"):
        assert want in show, show
    box.succeed("ps -o user= -C commonty-movies-convert | grep -qx commonty-movies")

with subtest("two conversions at once, each its own user id"):
    box.succeed(f"(/etc/movies-test/client {sock} > /tmp/c1 2>&1 &); (/etc/movies-test/client {sock} > /tmp/c2 2>&1 &)")
    box.wait_until_succeeds(f"test $(grep -lx done {out}/*.result | wc -l) = 2", timeout=120)
    infos = box.succeed(f"cat {out}/*.info")
    uids = sorted(int(u) for u in re.findall(r"^uid (\d+)$", infos, re.M))
    assert len(uids) == 2 and uids[0] != uids[1], infos
    assert all(61500 <= u <= 61563 for u in uids), infos
    # no group but its own, files its own alone
    for u in uids:
        assert f"groups {u}\n" in infos, infos
    assert infos.count("umask 0077") == 2, infos
    # no capability left: it can never become root again
    caps = re.findall(r"^Cap(?:Inh|Prm|Eff|Amb):\s*(\w+)$", infos, re.M)
    assert len(caps) == 8 and all(int(c, 16) == 0 for c in caps), infos

with subtest("neither reaches the other"):
    for u in uids:
        res = box.succeed(f"cat {out}/{u}.result")
        print(res)
        other = [x for x in uids if x != u][0]
        assert f"other {other}" in res, res
        for mine in ("own-session", "own-proc", "own-tmp"):
            assert f"{mine} reached" in res, res
        for what in ("tmp-read", "tmp-write", "proc-listed", "proc-environ", "proc-cmdline", "proc-mem", "ps", "signal", "session"):
            assert f"{what} refused" in res, f"{u}: {what}\n{res}"

with subtest("nothing outside the service reaches a conversion's session either"):
    url = box.succeed(f"cat {out}/{uids[0]}.url").strip()
    box.fail(f"curl -sf --max-time 5 -r 0-3 -o /dev/null '{url}'")
    box.fail(f"setpriv --reuid={uids[1]} --regid={uids[1]} --clear-groups curl -sf --max-time 5 -r 0-3 -o /dev/null '{url}'")

with subtest("the ids go back when the conversions end"):
    box.wait_until_succeeds("test $(cat /tmp/c1 /tmp/c2 | grep -c '^fail\\|^end') = 2", timeout=120)
    box.wait_until_fails("ps -eo uid= | grep -qE '^ *615[0-6][0-9]$'", timeout=60)
