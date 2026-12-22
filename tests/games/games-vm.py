import base64
import io
import json
import socket
import zipfile

game.start()
game.wait_for_unit("commonty-game.service")
game.wait_for_file("/run/commonty-game/control.sock")
game.wait_for_file("/dev/virtio-ports/commonty.game.0")

ids = iter(range(1, 1_000_000))


def channel(req):
    # as the box asks: one line on the channel, the answer carrying its id,
    # the line closed after
    rid = next(ids)
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(200)
    s.connect(str(game.state_dir / "game.sock"))
    s.sendall(json.dumps(dict(req, id=rid)).encode() + b"\n")
    f = s.makefile()
    while True:
        a = json.loads(f.readline())
        if a.get("id") == rid:
            break
    s.close()
    return a


def ask(req):
    out = game.succeed(
        "python3 -c 'import json,socket,sys; s=socket.socket(socket.AF_UNIX); "
        's.connect("/run/commonty-game/control.sock"); s.sendall(sys.argv[1].encode()+b"\\n"); '
        "f=s.makefile(); print(f.readline())' " + "'" + json.dumps(req) + "'"
    )
    return json.loads(out)


def running():
    a = channel({"do": "status"})["ok"]
    return a["spec"] and a["status"]["status"] == "running"


with subtest("nothing is installed before the box's spec"):
    assert channel({"do": "status"})["ok"]["spec"] is False
    assert ask({"do": "status"})["ok"]["spec"] is False
    assert "no spec" in channel({"do": "save"})["error"]
    game.succeed("[ $(stat -L -c %U /dev/virtio-ports/commonty.game.0) = container ]")
    game.fail("test -e /home/container/world")

with subtest("the spec over the game channel, once"):
    spec = json.loads(game.succeed("cat /etc/commonty-test/spec.json"))
    assert channel({"do": "spec", "spec": spec})["ok"]["taken"] is True
    assert channel({"do": "spec", "spec": spec})["ok"]["held"] is True
    for _ in range(120):
        if running():
            break
        game.sleep(1)
    assert running()

with subtest("the game serves its world, installed by its egg as the container user"):
    game.wait_until_succeeds("curl -sf http://127.0.0.1:8080/index.html -o /tmp/page && grep -c hello /tmp/page")
    game.succeed("[ $(stat -c %U /home/container/world/index.html) = container ]")
    game.succeed("[ -L /mnt/server ]")

with subtest("a setting reaches its config file as data, never as shell"):
    game.succeed("grep -c 'motd=hello; touch /tmp/owned' /home/container/server.properties")
    game.fail("test -e /tmp/owned")

with subtest("commands, players and a backup"):
    assert "said hi" in channel({"do": "command", "line": "hi"})["ok"]["answer"]
    assert ask({"do": "players"})["ok"]["players"] == []
    saved = channel({"do": "save"})["ok"]
    assert saved["files"] == 1, saved
    game.succeed("test -f /home/commonty-game/saves/000000000001/world/index.html")
    assert "error" in channel({"do": "kick", "name": "x\nstop"})

with subtest("a backup out and back in a piece at a time, then rolled back to"):
    listed = channel({"do": "backups"})["ok"]["backups"]
    assert [b["save"] for b in listed] == [1], listed
    got = b""
    while True:
        p = channel({"do": "backup-read", "save": 1, "offset": len(got)})["ok"]
        got += base64.b64decode(p["bytes_b64"])
        if p["end"]:
            break
    assert zipfile.ZipFile(io.BytesIO(got)).read("world/index.html") == b"hello\n"
    half = len(got) // 2
    channel({"do": "backup-write", "offset": 0, "bytes_b64": base64.b64encode(got[:half]).decode(), "end": False})["ok"]
    back = channel({"do": "backup-write", "offset": half, "bytes_b64": base64.b64encode(got[half:]).decode(), "end": True})["ok"]["save"]
    game.succeed("echo changed > /home/container/world/index.html")
    r = channel({"do": "rollback", "save": back})
    assert "ok" in r, r
    game.wait_until_succeeds("curl -sf http://127.0.0.1:8080/index.html | grep -c hello", timeout=120)
    game.succeed("grep -c changed /home/commonty-game/saves/%012d/world/index.html" % r["ok"]["before"])

with subtest("a runner started again in the same boot keeps its spec"):
    channel({"do": "stop"})
    game.succeed("systemctl restart commonty-game.service")
    game.wait_for_file("/run/commonty-game/control.sock")
    game.wait_until_succeeds(
        "python3 -c 'import json,socket; s=socket.socket(socket.AF_UNIX); "
        's.connect("/run/commonty-game/control.sock"); s.sendall(b"{\\"do\\":\\"status\\"}\\n"); '
        'a=json.loads(s.makefile().readline()); assert a["ok"]["status"]["status"]=="running", a\'',
        timeout=120,
    )

with subtest("stop is the egg's, and the game is gone after it"):
    assert channel({"do": "stop"})["ok"]["status"]["status"] == "stopped"
    print(game.succeed("tail -n 30 /home/commonty-game/game.log; ps -eo pid,pgid,args | grep -v ']$'"))
    game.wait_until_fails("curl -sf http://127.0.0.1:8080/index.html", timeout=30)
    game.succeed("systemctl is-active commonty-game.service")

with subtest("the vsock game channel answers the host alone"):
    # Cloud Hypervisor's game channel is vsock port 1025; a process of the
    # guest's own, over vsock's loopback (loaded here; the image never loads
    # it), is taken and closed unanswered
    game.succeed("modprobe vsock_loopback")
    game.wait_until_succeeds(
        "python3 -c 'import socket; s=socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM); s.settimeout(10); "
        's.connect((1, 1025)); s.sendall(b"{\\"do\\":\\"status\\",\\"id\\":1}\\n"); '
        'assert s.recv(100) == b"", "answered a guest process"\'',
        timeout=30,
    )
