import json

game.start()
game.wait_for_unit("commonty-game.service")
game.wait_for_file("/run/commonty-game/control.sock")


def ask(req):
    out = game.succeed(
        "python3 -c 'import json,socket,sys; s=socket.socket(socket.AF_UNIX); "
        's.connect("/run/commonty-game/control.sock"); s.sendall(sys.argv[1].encode()+b"\\n"); '
        "f=s.makefile(); print(f.readline())' " + "'" + json.dumps(req) + "'"
    )
    return json.loads(out)


game.wait_until_succeeds(
    "python3 -c 'import json,socket; s=socket.socket(socket.AF_UNIX); "
    's.connect("/run/commonty-game/control.sock"); s.sendall(b"{\\"do\\":\\"status\\"}\\n"); '
    'a=json.loads(s.makefile().readline()); assert a["ok"]["status"]["status"]=="running", a\'',
    timeout=120,
)

with subtest("the game serves its world, installed by its egg as the container user"):
    game.wait_until_succeeds("curl -sf http://127.0.0.1:8080/index.html -o /tmp/page && grep -c hello /tmp/page")
    game.succeed("[ $(stat -c %U /home/container/world/index.html) = container ]")
    game.succeed("[ -L /mnt/server ]")

with subtest("a setting reaches its config file as data, never as shell"):
    game.succeed("grep -c 'motd=hello; touch /tmp/owned' /home/container/server.properties")
    game.fail("test -e /tmp/owned")

with subtest("commands, players and a save"):
    assert "said hi" in ask({"do": "command", "line": "hi"})["ok"]["answer"]
    assert ask({"do": "players"})["ok"]["players"] == []
    saved = ask({"do": "save"})["ok"]
    assert saved["files"] == 1, saved
    game.succeed("test -f /var/lib/commonty-game/saves/000000000001/world/index.html")
    assert "error" in ask({"do": "kick", "name": "x\nstop"})

with subtest("stop is the egg's, and the game is gone after it"):
    assert ask({"do": "stop"})["ok"]["status"]["status"] == "stopped"
    print(game.succeed("tail -n 30 /var/lib/commonty-game/game.log; ps -eo pid,pgid,args | grep -v ']$'"))
    game.wait_until_fails("curl -sf http://127.0.0.1:8080/index.html", timeout=30)
    game.succeed("systemctl is-active commonty-game.service")
