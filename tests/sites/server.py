# Sites' servers on a box (tests/sites/server.nix).
import json

SERVER = """
const http = require('http'), fs = require('fs'), os = require('os');
const tries = (f) => { try { return String(f()); } catch (e) { return e.code; } };
setTimeout(() => http.createServer((q, r) => {
  if (q.url === '/end') process.exit(0);
  if (q.url === '/big') return r.end(Buffer.alloc(20e6, 'x'));
  const t = require('net').connect({ host: '1.1.1.1', port: 443, timeout: 3000 });
  const say = (net) => { t.destroy(); r.end(JSON.stringify({ url: q.url, word: process.env.WORD, net,
    nets: Object.keys(os.networkInterfaces()), memory: os.totalmem(), cpus: os.cpus().length,
    user: os.userInfo().username, folder: process.cwd(), port: process.env.PORT, node: process.version.split('.')[0],
    disks: ['vda', 'vdb'].map((d) => tries(() => fs.openSync('/dev/' + d))), system: tries(() => fs.writeFileSync('/etc/passwd', '')),
    seen: fs.readdirSync('/proc').filter((p) => +p && tries(() => fs.readFileSync(`/proc/${p}/cmdline`)).includes('socat')).length,
    rights: fs.readFileSync('/proc/self/status', 'utf8').match(/(?<=CapBnd:\\t|CapEff:\\t)\\w+/g).map((x) => parseInt(x, 16)),
    tool: tries(() => require('child_process').execFileSync('./tool')),
    kept: tries(() => { const was = fs.existsSync('kept'); fs.writeFileSync('kept', 'x'); return was; }) })); };
  t.on('connect', () => say('open')); t.on('timeout', () => say('silent')); t.on('error', (e) => say(e.code));
}).listen(process.env.PORT, 'localhost'), process.env.WORD === 'late' ? 3000 : 0);
"""

# the sites program's part: asks for a server, holds the connection, and asks
# the server what it is told to, a line each
PLAYS = """
import io, json, os, socket, sys, tarfile, time
one, word = sys.argv[1:3]
packed = io.BytesIO()
with tarfile.open(fileobj=packed, mode='w:gz') as t:
    # started as most are, by npm, with a program of a package's beside it
    for name, text in {'server.js': open('/etc/site-server.js').read(), 'package.json': json.dumps(dict(scripts=dict(start='node server.js'))),
                       'tool': "#!/usr/bin/env node\\nprocess.stdout.write('a tool')"}.items():
        i = tarfile.TarInfo('web app/' + name); i.size = len(text.encode()); i.mode = 0o755
        t.addfile(i, io.BytesIO(text.encode()))
archive = packed.getvalue()
command = word if word.startswith('exit') else f'WORD={word} ' + ('npm start' if one == 'a' else 'node server.js')
head = json.dumps(dict(deployment=one * 64, start=dict(folder='web app', command=command), size=len(archive))).encode()
began = time.monotonic()
line = 'every place is taken'
# one that has just ended may have its place for a moment
while line == 'every place is taken' and time.monotonic() - began < 2:
    for place in sorted(os.listdir('/run/commonty-site-places')):
        asked = socket.socket(socket.AF_UNIX); asked.settimeout(100)
        asked.connect('/run/commonty-site-places/' + place)
        says = asked.makefile()
        if says.readline() == 'here\\n':
            asked.sendall(head.ljust(8192, b'\\0') + archive)
            line = says.readline().strip()
            break
print(json.dumps([line, round(time.monotonic() - began, 2)]), flush=True)
if line != 'up': sys.exit(3)
asked.settimeout(0.2)
while True:
    try:
        if not asked.recv(100): print('ended', flush=True); break
    except TimeoutError: pass
    try: path = open(f'/tmp/{one}.ask').read()
    except FileNotFoundError: continue
    os.unlink(f'/tmp/{one}.ask')
    if path == 'close': break
    s = socket.socket(socket.AF_UNIX); s.settimeout(20)
    s.connect(f'/run/commonty-site-servers/{one * 64}/vsock.sock')
    s.sendall(b'CONNECT 8080\\n')
    f = s.makefile('rb'); f.readline()
    s.sendall(f'GET {path} HTTP/1.0\\r\\nhost: a\\r\\n\\r\\n'.encode())
    b = f.read()
    if b: b = b.split(b'\\r\\n\\r\\n', 1)[1].decode(); print(len(b) if path == '/big' else b, flush=True)
"""
WITHIN = "/run/commonty-site-servers"
KEPT = "/var/tmp/systemd-private-*-commonty-site-server*/tmp"


def begin(one, word):
    box.succeed(f"runuser -u commonty-sites -- sh -c 'python3 /tmp/plays.py {one} \"{word}\" > /tmp/{one}.out 2>&1 &'")


def said(one, lines):
    box.wait_until_succeeds(f"test $(wc -l < /tmp/{one}.out) -ge {lines} || grep -q Traceback /tmp/{one}.out", timeout=110)
    if "Traceback" in (all := box.succeed(f"cat /tmp/{one}.out")):
        raise Exception(all + box.succeed(f"ls -laR {WITHIN}; journalctl --no-pager -u 'commonty-site-server-*'"))
    return box.succeed(f"sed -n {lines}p /tmp/{one}.out").strip()


def tell(one, path):
    box.succeed(f"runuser -u commonty-sites -- sh -c 'printf %s {path} > /tmp/{one}.new && mv /tmp/{one}.new /tmp/{one}.ask'")


def nothing_left(one):
    box.wait_until_succeeds(f"! ls -d {WITHIN}/{one}* {KEPT}/{one}* 2>/dev/null | grep .", timeout=20)


box.start()
box.wait_for_unit("sockets.target")
box.succeed("test -c /dev/kvm")
box.succeed("cat > /etc/site-server.js <<'EOF'\n" + SERVER + "EOF")
box.succeed("cat > /tmp/plays.py <<'EOF'\n" + PLAYS + "EOF")
ports = box.succeed("ss -Htuln | sort")

with subtest("a server starts, answers, and reaches nothing"):
    begin("a", "first")
    up, took = json.loads(said("a", 1))
    if up != "up":
        print(box.succeed("journalctl --no-pager -u 'commonty-site-server-*'"))
    t.assertEqual(up, "up")
    print(f"the first server answered after {took} s")
    tell("a", "/a?b=c")
    is_ = json.loads(said("a", 2))
    t.assertEqual((is_["url"], is_["word"], is_["kept"]), ("/a?b=c", "first", "false"))
    t.assertNotIn(is_["net"], ("open", "silent"))
    t.assertEqual((is_["nets"], is_["cpus"]), (["lo"], 1))
    t.assertLess(is_["memory"], 512 << 20)
    t.assertEqual((is_["user"], is_["folder"], is_["port"], is_["node"], is_["tool"]), ("site", "/srv/site/web app", "3000", "v24", "a tool"))

with subtest("in its VM it is an ordinary user's, and reaches what is its own"):
    t.assertEqual((is_["disks"], is_["system"], is_["seen"], is_["rights"]), (["EACCES", "EACCES"], "EROFS", 0, [0, 0]))

with subtest("a long answer comes whole"):
    tell("a", "/big")
    t.assertEqual(said("a", 3), "20000000")

with subtest("the box opened no port, and the archive's space is free"):
    t.assertEqual(box.succeed("ss -Htuln | sort"), ports)
    box.succeed(f"test -d {KEPT}", f"test -z \"$(ls {KEPT} | grep -v folder)\"")

with subtest("nobody else asks for one or gets to one"):
    box.succeed("useradd --system other 2>/dev/null || true")
    for path in ("/run/commonty-site-places/1.sock", "/run/commonty-site-places/2.sock", f"{WITHIN}/{'a' * 64}/vsock.sock"):
        no = box.fail(f"runuser -u other -- python3 -c \"import socket; socket.socket(socket.AF_UNIX).connect('{path}')\" 2>&1")
        t.assertIn("PermissionError", no)

FIND = box.succeed("readlink -f $(command -v find)").strip()
with subtest("all together have a limit of their own"):
    total = int(box.succeed("awk '/MemTotal/ {print $2 * 1024}' /proc/meminfo"))
    t.assertLess(int(box.succeed("cat /sys/fs/cgroup/commonty.slice/commonty-siteservers.slice/memory.max")), total * 0.3)

with subtest("the program and its VM are nobody's in particular"):
    main = box.succeed("systemctl show -P MainPID $(systemctl list-units --plain --no-legend 'commonty-site-server-*' | cut -d' ' -f1)").strip()
    for pid in box.succeed(f"echo {main}; pgrep -P {main}").split():
        status = box.succeed(f"cat /proc/{pid}/status")
        t.assertIn("CapEff:\t0000000000000000", status)
        t.assertIn("NoNewPrivs:\t1", status)
        t.assertIn(int(box.succeed(f"stat -c %u /proc/{pid}")), range(61184, 65520))
        # nothing of the box's others is there: its own folder's place, no more
        t.assertEqual(box.succeed(f"nsenter -t {pid} -m {FIND} /run -mindepth 1 -maxdepth 1").split(), [WITHIN])
        t.assertEqual(box.succeed(f"nsenter -t {pid} -m {FIND} / -xdev -type s 2>/dev/null || true").split(), [])
        t.assertIn("commonty-siteservers.slice", box.succeed(f"cat /proc/{pid}/cgroup"))
        # a network of its own, with nothing in it but itself
        t.assertNotEqual(box.succeed(f"readlink /proc/{pid}/ns/net"), box.succeed("readlink /proc/1/ns/net"))

with subtest("a second runs beside it, a third is not taken"):
    begin("b", "second")
    up, took = json.loads(said("b", 1))
    t.assertEqual(up, "up")
    print(f"the second server answered after {took} s")
    # a visitor waits for it: about 1.4 s, so twice that is a fault
    t.assertLess(took, 3)
    begin("c", "third")
    t.assertEqual(json.loads(said("c", 1))[0], "every place is taken")
    tell("b", "/")
    tell("a", "/")
    t.assertEqual(json.loads(said("b", 2))["word"], "second")
    again = json.loads(said("a", 4))
    t.assertEqual((again["word"], again["kept"]), ("first", "true"))

with subtest("each is a user of its own, who gets to no other's"):
    owns = {one: box.succeed(f"stat -c %u {WITHIN}/{one * 64}").strip() for one in "ab"}
    t.assertNotEqual(owns["a"], owns["b"])
    starters = box.succeed("getent group commonty-site-starters | cut -d: -f3").strip()
    as_a = f"setpriv --reuid {owns['a']} --regid {owns['a']} --groups {starters} --"
    box.succeed(f"{as_a} ls {WITHIN}/{'a' * 64}")
    for no in (f"ls {WITHIN}", f"ls {WITHIN}/{'b' * 64}", f"mv {WITHIN}/{'b' * 64} {WITHIN}/x", f"python3 -c \"import socket; socket.socket(socket.AF_UNIX).connect('{WITHIN}/{'b' * 64}/vsock.sock')\""):
        said_ = box.fail(f"{as_a} {no} 2>&1")
        t.assertRegex(said_, "ermission denied|not permitted")

with subtest("one that is killed leaves nothing either"):
    tell("b", "close")
    nothing_left("b")
    # up is said once it listens, not before
    begin("e", "late")
    up, took = json.loads(said("e", 1))
    t.assertEqual(up, "up")
    t.assertGreater(took, 3)
    tell("e", "/")
    t.assertEqual(json.loads(said("e", 2))["word"], "late")
    owner = box.succeed(f"stat -c %u {WITHIN}/{'e' * 64}").strip()
    box.succeed(f"pkill -KILL -U {owner}")
    t.assertEqual(said("e", 3), "ended")
    nothing_left("e")
    begin("b", "second")
    t.assertEqual(json.loads(said("b", 1))[0], "up")

with subtest("what somebody left under a server's id is cleared away, what somebody has is not"):
    group = box.succeed("getent group commonty-site-starters | cut -d: -f3").strip()
    make = lambda user, one: box.succeed(f"setpriv --reuid {user} --regid {user} --groups {group} -- sh -c 'mkdir {WITHIN}/{one * 64} && touch {WITHIN}/{one * 64}/x'")
    make(65001, "f")
    make(65002, "9")
    box.succeed("systemd-run --unit=has --uid=65002 sleep 1000")
    tell("b", "close")
    nothing_left("b")
    begin("f", "after")
    t.assertEqual(json.loads(said("f", 1))[0], "up")
    box.succeed(f"test -e {WITHIN}/{'9' * 64}/x", f"test -d {WITHIN}/{'a' * 64}")
    tell("f", "close")
    nothing_left("f")
    box.succeed("systemctl stop has")
    begin("b", "second")
    t.assertEqual(json.loads(said("b", 1))[0], "up")
    nothing_left("9")

with subtest("it is gone with whoever asked, and with itself"):
    tell("b", "close")
    nothing_left("b")
    tell("a", "/end")
    t.assertEqual(said("a", 5), "ended")
    nothing_left("a")
    box.wait_until_fails("pgrep cloud-hyperviso", timeout=20)

with subtest("one that never listens is said so and leaves nothing"):
    begin("d", "exit 1")
    t.assertTrue(json.loads(said("d", 1))[0].startswith("no "))
    nothing_left("d")

with subtest("a visitor of a site has its server's answer, by the sites program's own code"):
    box.succeed("python3 - <<'EOF'\nimport io, tarfile\nfrom json import dumps\nwith tarfile.open('/etc/site-server.tar.gz', 'w:gz') as t:\n    for name, text in {'server.js': open('/etc/site-server.js').read(), 'package.json': dumps(dict(scripts=dict(start='node server.js'))), 'tool': '#!/bin/sh'}.items():\n        i = tarfile.TarInfo('web app/' + name); i.size = len(text.encode()); i.mode = 0o755\n        t.addfile(i, io.BytesIO(text.encode()))\nEOF")
    box.succeed("systemctl start site")
    ask = "curl -sS --max-time 60 -H 'host: page--test.test' http://127.0.0.1:7497"
    # a file starts nothing
    t.assertEqual(box.wait_until_succeeds(f"{ask}/about", timeout=30), "a file")
    box.fail("pgrep cloud-hyperviso")
    first, began = box.succeed(f"{ask}/cart?a=b -w ' %{{time_total}}'").rsplit(" ", 1)
    is_ = json.loads(first)
    print(f"the first visitor of a site waited {began} s")
    t.assertEqual((is_["url"], is_["word"], is_["nets"]), ("/cart?a=b", "site", ["lo"]))
    t.assertLess(float(began), 4)
    t.assertEqual(json.loads(box.succeed(f"{ask}/cart -d x=1"))["kept"], "true")
    # gone with the program
    box.succeed("systemctl stop site")
    box.wait_until_succeeds(f"! ls {WITHIN} | grep .", timeout=20)
    box.wait_until_fails("pgrep cloud-hyperviso", timeout=20)
