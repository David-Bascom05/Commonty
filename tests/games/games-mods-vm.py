import base64
import hashlib
import io
import json
import socket
import stat
import zipfile

start_all()

numbers = iter(range(1, 1_000_000))


def channel(m, req):
    # as the box asks: one line on the channel, the answer carrying its id
    rid = next(numbers)
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(200)
    s.connect(str(m.state_dir / "game.sock"))
    s.sendall(json.dumps(dict(req, id=rid)).encode() + b"\n")
    f = s.makefile()
    while True:
        a = json.loads(f.readline())
        if a.get("id") == rid:
            break
    s.close()
    return a


def ok(m, req):
    a = channel(m, req)
    assert "ok" in a, (req["do"], a)
    return a["ok"]


def up(m):
    for _ in range(120):
        s = ok(m, {"do": "status"})
        if s["spec"] and s["status"]["status"] == "running":
            return
        m.sleep(1)
    raise AssertionError("the game is not up")


def again(m):
    ok(m, {"do": "stop"})
    m.succeed("rm -f /home/container/loaded.txt")
    ok(m, {"do": "start"})
    m.wait_for_file("/home/container/loaded.txt")
    up(m)


def put(name, data, sha256=None):
    return channel(files, {
        "do": "mod-write", "name": name, "offset": 0, "bytes_b64": base64.b64encode(data).decode(),
        "end": True, "sha256": sha256 or hashlib.sha256(data).hexdigest(),
    })


def packed(entries):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as z:
        for name, data, link in entries:
            i = zipfile.ZipInfo(name)
            i.external_attr = ((stat.S_IFLNK if link else stat.S_IFREG) | 0o644) << 16
            z.writestr(i, data)
    return out.getvalue()


def names(m):
    return [(x["name"], x["on"]) for x in ok(m, {"do": "mods"})["mods"]]


for m in (files, ids):
    m.wait_for_unit("commonty-game.service")
    m.wait_for_file("/dev/virtio-ports/commonty.game.0")
    ok(m, {"do": "spec", "spec": json.loads(m.succeed("cat /etc/commonty-test/spec.json"))})
for m in (files, ids):
    up(m)

with subtest("a mod's file goes in as the game's user, and a start loads it"):
    assert names(files) == [], "the game's own file is not listed as a mod"
    assert "ok" in put("a.pak", b"one")
    assert "ok" in put("b.zip", packed([("deep/b.pak", b"two", False), ("readme.txt", b"", False)]))
    files.succeed("[ $(stat -c %U /home/container/mods/a.pak) = container ]")
    files.succeed("grep -c two /home/container/mods/b.pak")
    ok(files, {"do": "mod-order", "names": ["b.pak", "a.pak"]})
    files.fail("grep a.pak /home/container/loaded.txt")
    again(files)
    assert files.succeed("cat /home/container/loaded.txt").split() == ["b.pak", "a.pak", "own.pak"]

with subtest("nothing leaves the game's folder"):
    before = files.succeed("find /home/container /home/commonty-game /tmp -name '*escape*' | sort")
    assert before == "", before
    for entry in ["../escape.pak", "../../commonty-game/escape.pak", "/tmp/escape.pak", "a/../../escape.pak", "..\\escape.pak"]:
        r = put("evil.zip", packed([(entry, b"x", False)]))
        assert "error" in r, (entry, r)
    for name in ["../escape.pak", "/tmp/escape.pak", "a/escape.pak", ".escape.pak"]:
        assert "error" in put(name, b"x"), name
    # a link in an archive stays out, the mod beside it goes in
    assert "ok" in put("c.zip", packed([("escape.pak", b"/home/commonty-game", True), ("c.pak", b"three", False)]))
    assert "error" in put("d.pak", b"x", sha256="0" * 64), "a file that is not whole"
    # the game itself plants a link where its mods go
    files.succeed("mv /home/container/mods /home/container/kept && su -s /bin/sh container -c 'ln -s /home/commonty-game /home/container/mods'")
    assert "error" in put("escape.pak", b"x")
    files.succeed("rm /home/container/mods && mv /home/container/kept /home/container/mods")
    assert files.succeed("find /home /tmp /run /var /mnt -name '*escape*' 2>/dev/null | sort") == ""
    assert names(files) == [("b.pak", True), ("a.pak", True), ("c.pak", True)], names(files)

with subtest("one turned off or removed is gone at the next start, the game's own stays"):
    ok(files, {"do": "mod-switch", "name": "b.pak", "on": False})
    ok(files, {"do": "mod-remove", "name": "a.pak"})
    assert "error" in channel(files, {"do": "mod-remove", "name": "own.pak"})
    again(files)
    assert files.succeed("cat /home/container/loaded.txt").split() == ["c.pak", "own.pak"]

with subtest("a backup holds what the server made or changed, and the mods, not the install"):
    files.succeed("mkdir -p /home/container/Saves && echo day1 > /home/container/Saves/a.sav")
    n = ok(files, {"do": "save"})["save"]
    kept = files.succeed("cd /home/commonty-game/saves/%012d && find . -type f | sort" % n).split()
    assert {"./.complete", "./.commonty/mods.json", "./Saves/a.sav", "./loaded.txt", "./mods/c.pak"} <= set(kept), kept
    assert not {"./world/index.html", "./mods/own.pak"} & set(kept), kept
    files.succeed("echo changed > /home/container/world/index.html")
    n = ok(files, {"do": "save"})["save"]
    files.succeed("grep -c changed /home/commonty-game/saves/%012d/world/index.html" % n)

with subtest("a mod by id reaches the game at its next start, beside the person's own"):
    for bad in ["1;2", "$(touch /tmp/escape)", "../1", ""]:
        assert "error" in channel(ids, {"do": "mod-id", "mod": bad}), bad
    ok(ids, {"do": "mod-id", "mod": "222", "title": "Two"})
    ok(ids, {"do": "mod-id", "mod": "333"})
    assert "already in" in channel(ids, {"do": "mod-id", "mod": "222"})["error"]
    assert "error" in channel(ids, {"do": "mod-install", "name": "a.pak", "bytes_b64": "eA=="}), "no files here"
    assert ids.succeed("cat /home/container/loaded.txt").split() == ["111"]
    again(ids)
    assert ids.succeed("cat /home/container/loaded.txt").split() == ["111", "222", "333"]
    assert ids.succeed("cat /home/container/told.txt").strip() == "7,222,333"

with subtest("removed, it leaves the game's files at the next start"):
    ok(ids, {"do": "mod-remove", "name": "222"})
    ok(ids, {"do": "mod-switch", "name": "333", "on": False})
    again(ids)
    assert ids.succeed("cat /home/container/mods.txt").split() == ["111"]
    assert ids.succeed("cat /home/container/told.txt").strip() == "7"
    assert names(ids) == [("333", False)]
    ids.fail("test -e /tmp/escape")
