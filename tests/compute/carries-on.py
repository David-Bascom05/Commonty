#!/usr/bin/env python3
"""A computer carries on: the box's service with a real Debian guest on QEMU.

  carries-on.py BOX_BINARY DEBIAN_GENERICCLOUD_QCOW2 [--with-agent] [CASE...]

BOX_BINARY is commonty-compute-box; the image is Debian's own
(cloud.debian.org, debian-12-genericcloud-amd64.qcow2). Needs root,
qemu-system-x86_64, qemu-img, mkfs.fat, mcopy and python's cryptography, and
reaches deb.debian.org for one package. With /dev/kvm it takes a minute or two,
without it about ten. An older build of the systemd and the box's network service have stand-ins
here: compute-boot is the test with the real ones.

Cases, in this order on one computer (all without a CASE):
  agent   installed at a later start when the first had no internet
  answer  a late answer of the guest agent is not taken for another request's
  thaw    the guest thawed after the service died during a save now, and the
          next save works though the one that ended halfway left its mark
  room    paused with its box full, said so, and on again once there is room
--with-agent puts the agent in the image first, for the other cases alone.
"""
import http.server
import json
import os
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

ID = "0123456789abcdef"
UID = 62500
GIB = 1 << 30
CASES = ["agent", "answer", "thaw", "room"]

args = [a for a in sys.argv[1:] if not a.startswith("--")]
binary, image = map(os.path.abspath, args[:2])
cases = args[2:] or CASES
top = tempfile.mkdtemp(prefix="carries-on-", dir="/var/tmp")
os.chmod(top, 0o755)
# where the computer's user may run it too
binary = shutil.copy(binary, os.path.join(top, "commonty-compute-box"))
state, run, images = (os.path.join(top, d) for d in ("state", "run", "images"))
server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), None)
PROXY = server.server_address[1]
key = Ed25519PrivateKey.from_private_bytes(bytes([9] * 32))


def sh(*a, **kw):
    return subprocess.run(a, check=True, stdout=subprocess.PIPE, text=True, **kw).stdout


def script(name, text):
    p = os.path.join(top, name)
    with open(p, "w") as f:
        f.write(text)
    os.chmod(p, 0o755)
    return p


def wait(what, secs, f):
    end = time.time() + secs
    while True:
        got = f()
        if got:
            return got
        assert time.time() < end, f"{what}: not within {secs} s"
        time.sleep(1)


# the guest's apt goes through here, when `up`: the internet of this test
class Internet(http.server.BaseHTTPRequestHandler):
    up = False

    def do_GET(self):
        if not Internet.up:
            return self.send_error(503)
        try:
            with urllib.request.urlopen(self.path, timeout=60) as r:
                body = r.read()
        except urllib.error.HTTPError as e:
            return self.send_error(e.code)
        self.send_response(200)
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *a):
        pass


# the box's network service: any node gets a link that leads nowhere
def attach(path):
    s = socket.socket(socket.AF_UNIX)
    s.bind(path)
    s.listen()
    ends = []
    while True:
        c, _ = s.accept()
        c.makefile().readline()
        ours, theirs = socket.socketpair()
        ends.append(ours)
        line = json.dumps(dict(mac="02:5e:00:11:22:33", v4=None, v6="fd12::2/48", dns=["fd12::53"], domain="internal", mtu=1280)) + "\n"
        socket.send_fds(c, [line.encode()], [theirs.fileno()])
        theirs.close()
        c.close()


def prepare():
    """The image with its apt sent to `Internet`, and the agent if asked"""
    raw = os.path.join(top, "debian.raw")
    sh("qemu-img", "convert", "-O", "raw", image, raw)
    loop = sh("losetup", "-f", "--show", "-P", raw).strip()
    m = os.path.join(top, "m")
    os.mkdir(m)
    try:
        wait("the image's partitions", 10, lambda: os.path.exists(loop + "p1") or subprocess.run(["partx", "-a", loop], stderr=subprocess.DEVNULL) and None)
        sh("mount", loop + "p1", m)
        with open(m + "/etc/apt/apt.conf.d/99test", "w") as f:
            f.write(f'Acquire::http::Proxy "http://10.0.2.2:{PROXY}";\nAcquire::Retries "0";\n')
        shutil.rmtree(m + "/etc/apt/sources.list.d")
        os.mkdir(m + "/etc/apt/sources.list.d")
        with open(m + "/etc/apt/sources.list", "w") as f:
            f.write("deb http://deb.debian.org/debian bookworm main\n")
        if "--with-agent" in sys.argv:
            Internet.up = True
            conf = ["-o", f"Acquire::http::Proxy=http://127.0.0.1:{PROXY}"]
            sh("mount", "--bind", "/dev", m + "/dev")
            try:
                sh("chroot", m, "apt-get", *conf, "-q", "update")
                sh("chroot", m, "apt-get", *conf, "-qy", "install", "qemu-guest-agent")
            finally:
                sh("umount", m + "/dev")
            Internet.up = False
    finally:
        subprocess.run(["umount", m])
        sh("losetup", "-d", loop)
    sh("qemu-img", "convert", "-O", "qcow2", raw, os.path.join(images, "debian.qcow2"))
    os.remove(raw)


def config():
    units = os.path.join(top, "units")
    os.mkdir(units)
    kvm = os.path.exists("/dev/kvm")
    qemu = script("qemu", "#!/usr/bin/env python3\nimport os, sys\nkvm = %r\na = [x if kvm else x.replace('accel=kvm', 'accel=tcg').replace('host,vmx=off,svm=off', 'max') for x in sys.argv[1:]]\nos.execvp('qemu-system-x86_64', ['qemu-system-x86_64', *a])\n" % kvm)
    # a unit is its process, as the unit's user
    systemd_run = script("systemd-run", f"""#!/usr/bin/env python3
import subprocess, sys
a = sys.argv[1:]
i = a.index('--')
opt = dict(x[2:].split('=', 1) for x in a[:i] if x.startswith('--') and '=' in x and not x.startswith('--property'))
uid = int(opt['uid'])
cmd = dict(args=a[i + 1:], user=uid, group=uid, extra_groups=[])
if '--wait' in a:
    sys.exit(subprocess.run(**cmd).returncode)
log = open('{top}/qemu.log', 'a')
p = subprocess.Popen(**cmd, stdin=subprocess.DEVNULL, stdout=log, stderr=log, start_new_session=True)
open('{units}/' + opt['unit'] + '.service', 'w').write(str(p.pid))
""")
    systemctl = script("systemctl", f"""#!/usr/bin/env python3
import os, signal, sys, time
f = '{units}/' + sys.argv[-1]
def up():
    try:
        return open('/proc/' + open(f).read() + '/stat').read().rsplit(')', 1)[1].split()[0] != 'Z'
    except OSError:
        return False
if sys.argv[1] == 'is-active':
    sys.exit(0 if up() else 3)
if sys.argv[1] == 'stop' and up():
    os.kill(int(open(f).read()), signal.SIGKILL)
    while up():
        time.sleep(0.05)
""")
    c = dict(fleet="06" * 32, controller_key=key.public_key().public_bytes_raw().hex(), controller_epoch=1, box_id=7,
             uids=[UID, UID + 9], state=state, run=run, qemu=qemu, qemu_img=shutil.which("qemu-img"), images=images, nested=False,
             attach=os.path.join(top, "attach.sock"), systemd_run=systemd_run, systemctl=systemctl,
             mkfs_fat=shutil.which("mkfs.fat"), mcopy=shutil.which("mcopy"), cpu_millis=4000, memory=4 * GIB, now_gid=0)
    with open(os.path.join(top, "config.json"), "w") as f:
        json.dump(c, f)


service = [None]


def serve():
    log = open(os.path.join(top, "service.log"), "a")
    service[0] = subprocess.Popen([binary, "serve", os.path.join(top, "config.json")], stdout=log, stderr=log)
    wait("the service", 20, lambda: subprocess.run([binary, "order", os.path.join(top, "config.json")], input='{"ask":"status"}', text=True, capture_output=True).returncode == 0)


seq = [0]


def ordering(o):
    seq[0] += 1
    env = dict(fleet="06" * 32, audience="compute/box/7", sender=0, epoch=1, sequence=seq[0], expires=int(time.time()) + 100, operation="compute-v1", payload=json.dumps(o))
    out = b"commonty-control/v1\0"
    for k in ("fleet", "audience", "operation", "payload"):
        b = env[k].encode()
        out += struct.pack(">I", len(b)) + b
    for k in ("sender", "epoch", "sequence", "expires"):
        out += struct.pack(">Q", env[k])
    env["signature"] = key.sign(out).hex()
    p = subprocess.Popen([binary, "order", os.path.join(top, "config.json")], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    p.stdin.write(json.dumps(env))
    p.stdin.close()
    return p


def order(o):
    p = ordering(o)
    out, err = p.stdout.read(), p.stderr.read()
    assert p.wait() == 0, f"{o}: {err}"
    return json.loads(out)


def now():
    out = sh(binary, "now", os.path.join(top, "config.json"), input=json.dumps(dict(node="dev.dana")))
    v = json.loads(out)
    return v.get("ok", v)


def sock(name):
    s = socket.socket(socket.AF_UNIX)
    s.connect(os.path.join(run, ID, "vm", name))
    return s


def qmp(*asks):
    """The answers of QEMU's monitor, on a line of the test's own"""
    with sock("qmp.sock") as s:
        s.settimeout(30)
        f = s.makefile("rw")
        f.readline()
        got = []
        for a in (dict(execute="qmp_capabilities"), *asks):
            f.write(json.dumps(a) + "\n")
            f.flush()
            while True:
                v = json.loads(f.readline())
                if "event" not in v:
                    break
            got.append(v)
        return got[1:]


def agent(ask, secs=5):
    """The guest agent's answer to the test, or None"""
    with sock("agent.sock") as s:
        s.settimeout(secs)
        n = int.from_bytes(os.urandom(6), "big")
        try:
            s.sendall(b"\xff" + json.dumps({"execute": "guest-sync-delimited", "arguments": {"id": n}}).encode() + b"\n")
            f = s.makefile("rb")
            while json.loads(f.readline().replace(b"\xff", b"") or b"{}").get("return") != n:
                pass
            s.sendall(json.dumps(ask).encode() + b"\n")
            return json.loads(f.readline())
        except (TimeoutError, ValueError):
            return None


def ping():
    v = agent(dict(execute="guest-ping"), 3)
    return v is not None and "return" in v


def in_guest(cmd, secs=60):
    """`cmd` run by the guest's shell: its exit code and output"""
    pid = agent(dict(execute="guest-exec", arguments={"path": "/bin/sh", "arg": ["-c", cmd], "capture-output": True}))["return"]["pid"]
    import base64
    st = wait(cmd, secs, lambda: (lambda v: v and v.get("return", {}).get("exited") and v["return"])(agent(dict(execute="guest-exec-status", arguments={"pid": pid}))))
    return st["exitcode"], base64.b64decode(st.get("out-data", "")).decode()


BOOT = 420


def case_agent():
    # no agent: the first start had no internet. It is on by its console
    end = time.time() + BOOT
    console = b""
    with sock("console.sock") as s:
        s.settimeout(5)
        while b"finished at" not in console:
            assert time.time() < end, console[-2000:].decode(errors="replace")
            try:
                console += s.recv(4096)
            except TimeoutError:
                pass
    assert not ping(), "the image has the agent already"
    Internet.up = True
    order(dict(do="stop", id=ID))
    order(dict(do="start", id=ID))
    wait("the agent, at a later start", BOOT, ping)


def case_answer():
    wait("the agent", BOOT, ping)
    # an agent too slow for a few asks: their answers come later, to whoever
    # is there then
    agent(dict(execute="guest-exec", arguments={"path": "/bin/sh", "arg": ["-c", "p=$(pidof qemu-ga); sleep 1; kill -STOP $p; sleep 24; kill -CONT $p"]}))
    wait("the agent stopped", 10, lambda: not ping())
    slow = 0
    while True:
        began = time.time()
        v = now()
        took = time.time() - began
        if v["root"]:
            break
        # nothing known is said only when its time was up, never because
        # another ask's answer came first
        assert took > 2.5, f"not the answer to this ask, after {took:.1f} s: {v}"
        slow += 1
        assert slow < 20, v
        # an answer is given again for two seconds
        time.sleep(2.2)
    assert slow >= 2 and v["root"]["total"] > GIB, (slow, v)


def case_thaw():
    wait("the agent", BOOT, ping)
    # the mark a save leaves that ended halfway
    [v] = qmp(dict(execute="transaction", arguments={"actions": [
        {"type": "block-dirty-bitmap-add", "data": {"node": n, "name": "save-1", "persistent": True}} for n in ("root", "home")]}))
    assert "return" in v, v
    status = dict(execute="guest-fsfreeze-status")
    # the service dies between the freeze and the thaw: its pipe to QEMU's
    # monitor is held still the moment it appears
    p = ordering(dict(do="save-now", id=ID))
    end = time.time() + 60
    pipe = None
    while not pipe:
        assert time.time() < end and p.poll() is None, "the save ended before it was caught"
        for task in os.listdir(f"/proc/{service[0].pid}/task"):
            try:
                for child in open(f"/proc/{service[0].pid}/task/{task}/children").read().split():
                    if b"qmp.sock" in open(f"/proc/{child}/cmdline", "rb").read():
                        os.kill(int(child), signal.SIGSTOP)
                        pipe = int(child)
            except OSError:
                pass
    service[0].kill()
    service[0].wait()
    os.kill(pipe, signal.SIGKILL)
    p.wait()
    assert agent(status)["return"] == "frozen"
    serve()
    wait("thawed", 60, lambda: (agent(status, 10) or {}).get("return") == "thawed")
    assert in_guest("echo x > /home/thawed && sync")[0] == 0
    # one that ends halfway counts no save: this is the first
    assert order(dict(do="save-now", id=ID))["save"] == 1
    assert order(dict(do="save-now", id=ID))["save"] == 2


def case_room():
    wait("the agent", BOOT, ping)
    full = os.path.join(state, "full")
    v = os.statvfs(state)
    with open(full, "wb") as f:
        os.posix_fallocate(f.fileno(), 0, v.f_bavail * v.f_frsize - (20 << 20))
    agent(dict(execute="guest-exec", arguments={"path": "/bin/sh", "arg": ["-c", "dd if=/dev/urandom of=/home/big bs=1M count=100 && sync && sha256sum /home/big > /home/sum && sync"]}))
    state_of = lambda: qmp(dict(execute="query-status"))[0]["return"]["status"]
    wait("paused", 120, lambda: state_of() == "io-error")
    wait("said in the app", 60, lambda: now().get("noRoom"))
    # a little room is not enough: it would stop again at once
    os.truncate(full, os.path.getsize(full) - (200 << 20))
    time.sleep(45)
    assert state_of() == "io-error"
    os.remove(full)
    wait("on again", 60, lambda: state_of() == "running")
    wait("said no more", 30, lambda: now().get("noRoom") is False)
    assert [e["what"] for e in now()["events"]][-2:] == ["no-room", "room"], now()
    wait("the file whole", 120, lambda: in_guest("sha256sum -c /home/sum")[0] == 0)


def main():
    os.mkdir(state)
    os.mkdir(images)
    sh("mount", "-t", "tmpfs", "-o", "size=4G,mode=755", "tmpfs", state)
    server.RequestHandlerClass = Internet
    threading.Thread(target=server.serve_forever, daemon=True).start()
    failed = []
    try:
        prepare()
        config()
        threading.Thread(target=attach, args=(os.path.join(top, "attach.sock"),), daemon=True).start()
        serve()
        settings = dict(id=ID, name="Dev box", os="debian", cpuMillis=2000, memory=GIB, rootBytes=8 * GIB, homeBytes=GIB, where="any",
                        nested=False, networks=[dict(network="00" * 32, node="dev.dana")])
        ssh_key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI" + "A" * 43
        order(dict(do="create", settings=settings, user="dana", ssh_keys=[ssh_key]))
        order(dict(do="start", id=ID))
        for c in cases:
            began = time.time()
            try:
                globals()[f"case_{c}"]()
                print(f"{c}: ok ({time.time() - began:.0f} s)", flush=True)
            except Exception as e:
                failed.append(c)
                print(f"{c}: FAILED: {type(e).__name__}: {e}", flush=True)
    finally:
        if service[0]:
            service[0].kill()
        subprocess.run([os.path.join(top, "systemctl"), "stop", f"commonty-computer-{ID}.service"])
        if failed or sys.exc_info()[0]:
            for log in ("service.log", "qemu.log"):
                if os.path.exists(os.path.join(top, log)):
                    print(f"-- {log}\n" + open(os.path.join(top, log)).read()[-3000:], flush=True)
        subprocess.run(["umount", state])
        shutil.rmtree(top)
    sys.exit(1 if failed else 0)


signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
main()
