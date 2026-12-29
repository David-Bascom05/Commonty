# A site's server in its guest (tests/sites/guest.nix).
import io
import json
import os
import tarfile

SERVER = """
const http = require('http'), fs = require('fs'), os = require('os');
const tries = (f) => { try { return String(f()); } catch (e) { return e.code; } };
setTimeout(() => http.createServer((q, r) => {
  if (q.url === '/end') process.exit(1);
  r.end(JSON.stringify({
    url: q.url, user: os.userInfo().username, folder: process.cwd(), word: process.env.WORD,
    port: process.env.PORT, node: process.version.split('.')[0], nets: Object.keys(os.networkInterfaces()),
    disk: tries(() => fs.readdirSync('/dev/disk')), raw: tries(() => fs.openSync('/dev/vda')),
    system: tries(() => fs.writeFileSync('/etc/passwd', '')), own: tries(() => fs.writeFileSync('kept', 'x')),
    tool: tries(() => require('child_process').execFileSync('./tool')),
  }));
}).listen(process.env.PORT, 'localhost'), 5000);
"""

# asks as the box does, over the VM's vsock
ASK = """
import socket, sys
s = socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM)
s.settimeout(20)
s.connect((1, 8080))
s.sendall(f'GET {sys.argv[1]} HTTP/1.1\\r\\nhost: a\\r\\nconnection: close\\r\\n\\r\\n'.encode())
b = b''
while (n := s.recv(65536)): b += n
print(b.split(b'\\r\\n\\r\\n', 1)[1].split(b'\\r\\n')[-1 if b'chunked' not in b else 1].decode())
"""


def disk(start, files):
    packed = io.BytesIO()
    with tarfile.open(fileobj=packed, mode="w:gz") as t:
        for name, text in files.items():
            i = tarfile.TarInfo(name)
            i.size = len(text)
            # an archive names whoever built it: here they are nobody
            i.uid = i.gid = 0
            i.mode = 0o755
            t.addfile(i, io.BytesIO(text.encode()))
    archive = packed.getvalue()
    head = json.dumps({"deployment": "ab" * 32, "start": start, "size": len(archive)}).encode()
    whole = head.ljust(8192, b"\0") + archive
    whole += bytes(-len(whole) % 4096)
    path = os.path.join(os.environ.get("TMPDIR", "/tmp"), "archive.disk")
    with open(path, "wb") as f:
        f.write(whole)
    os.environ["COMMONTY_SITE_DISK"] = path


# started as most are, by npm, with a program of a package's beside it
disk(
    {"folder": "web app", "command": "npm start"},
    {
        "web app/server.js": SERVER,
        "web app/package.json": json.dumps({"scripts": {"start": "WORD='two words' node server.js"}}),
        "web app/tool": "#!/usr/bin/env node\nprocess.stdout.write('a tool')",
    },
)
site.start()

with subtest("nothing is taken before the server listens"):
    site.wait_for_unit("site.service")
    site.succeed("cat > /tmp/ask.py <<'EOF'\n" + ASK + "EOF")
    # refused at once, not left waiting: the box asks again until it is taken
    said = site.fail("python3 /tmp/ask.py /early 2>&1")
    t.assertIn("ConnectionResetError", said)

with subtest("the server answers over the VM's own way in"):
    site.wait_for_unit("site-channel.socket")
    said = json.loads(site.succeed("python3 /tmp/ask.py '/a?b=c'"))
    t.assertEqual(said["url"], "/a?b=c")
    t.assertEqual(said["tool"], "a tool")
    t.assertEqual((said["folder"], said["word"], said["port"], said["node"]), ("/srv/site/web app", "two words", "3000", "v24"))

with subtest("it is an ordinary user's and reaches what is its own"):
    t.assertEqual(said["user"], "site")
    t.assertEqual((said["disk"], said["raw"], said["system"], said["own"]), ("ENOENT", "ENOENT", "EACCES", "undefined"))

with subtest("the VM ends with it"):
    site.execute("python3 /tmp/ask.py /end >&2 &", check_return=False)
    site.wait_for_shutdown()
