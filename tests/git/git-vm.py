import json

start_all()
box.wait_for_unit("multi-user.target")
client.wait_for_unit("multi-user.target")

store = "HOME=/root COMMONTY_STORAGE_DIR=/root/device"
env = "HOME=/root COMMONTY_AGENT=/root/agent/agent.sock GIT_AUTHOR_NAME=Ann GIT_AUTHOR_EMAIL=ann@example.org GIT_COMMITTER_NAME=Ann GIT_COMMITTER_EMAIL=ann@example.org"
box.succeed(f"{store} commonty-storage init --name laptop")
box.succeed(f"{store} commonty-storage boxes add /var/lib/store --region r --home h --name box")
# the device answers git through its agent, as the app does (keys in files: tests only)
box.succeed("(sleep infinity | commonty-test-agent serve /root/device ann /root/agent/agent.sock > /root/agent.log 2>&1 &)")
box.wait_until_succeeds("grep -q ready /root/agent.log", timeout=60)
# what turning Developer settings on does: git-lfs's filters for the user
box.succeed("HOME=/root git lfs install --skip-repo")
owner = box.succeed("commonty-test-agent owner /root/device").strip()
box.succeed(f"echo 'ann {owner}' > /var/lib/names")

box.succeed(
    f"mkdir -p /root/w && cd /root/w && git init -q -b main"
    " && printf '# Demo\\nServed from a VM.\\n' > README.md"
    f" && git add -A && {env} git commit -q -m First"
    f" && git remote add origin commonty://ann/demo && {env} git push -q origin main"
)
box.succeed(f"{env} commonty-cli git describe demo --description 'A demo in a VM'")
box.succeed(f"{env} commonty-cli git public demo --yes")
first = box.succeed("cd /root/w && git rev-parse HEAD").strip()

# a large file through stock git-lfs
box.succeed(
    "mkdir -p /root/l && cd /root/l && git init -q -b main && git lfs track '*.bin'"
    " && head -c 3000000 /dev/urandom > data.bin"
    f" && git add -A && {env} git commit -q -m Data"
    f" && git remote add origin commonty://ann/media && {env} git push -q origin main"
)
assert "oid sha256:" in box.succeed("cd /root/l && git cat-file blob HEAD:data.bin")
box.succeed(f"{env} commonty-cli git public media --yes")
data_sum = box.succeed("sha256sum /root/l/data.bin").split()[0]

box.systemctl("start commonty-git")
box.wait_for_open_port(7490)
client.wait_until_succeeds("curl -sf http://box:7490/api/v1/repos/ann/demo", timeout=60)

# cloned with stock git, no account
client.succeed("git clone -q http://box:7490/ann/demo.git /tmp/c")
assert "Served from a VM" in client.succeed("cat /tmp/c/README.md")
card = json.loads(client.succeed("curl -sf http://box:7490/api/v1/repos/ann/demo"))
assert card["description"] == "A demo in a VM", card
hits = json.loads(client.succeed("curl -sf 'http://box:7490/api/v1/search/code?q=served'"))
assert hits["hits"][0]["path"] == "README.md", hits
# the large file, cloned with plain git-lfs through the box's batch API
client.succeed("git lfs install")
client.wait_until_succeeds("curl -sf http://box:7490/api/v1/repos/ann/media", timeout=60)
client.succeed("git clone -q http://box:7490/ann/media.git /tmp/m")
assert client.succeed("sha256sum /tmp/m/data.bin").split()[0] == data_sum
# an unknown repository: Git LFS's not found, in its own JSON
lfs_post = "curl -s -o /tmp/out -w '%{http_code}' -X POST -H 'Content-Type: application/vnd.git-lfs+json'"
code = client.succeed(
    f"{lfs_post} -d '{{\"operation\":\"download\",\"objects\":[]}}' http://box:7490/ann/nope.git/info/lfs/objects/batch"
)
assert code == "404", code
assert json.loads(client.succeed("cat /tmp/out"))["message"], "no message"

# no pushing over HTTP
client.succeed("cd /tmp/c && git config user.name x && git config user.email x@example.org && echo x > x && git add x && git commit -q -m x")
client.fail("cd /tmp/c && git push origin main")

# a second push; then its record taken from the store and the service
# restarted: the box still serves the newest tip
box.succeed(f"cd /root/w && echo two >> README.md && {env} git commit -q -am Second && {env} git push -q origin main")
second = box.succeed("cd /root/w && git rev-parse HEAD").strip()
client.wait_until_succeeds(f"git ls-remote http://box:7490/ann/demo.git refs/heads/main | grep -q {second}", timeout=60)
newest = box.succeed(
    "for f in /var/lib/store/git/pub/demo/tips/*; do"
    f" grep -aq {second} $f && echo $f; done; true"
).strip()
assert newest, "no record of the second push"
box.succeed(f"mv {newest} /root/withheld")
box.systemctl("restart commonty-git")
box.wait_for_open_port(7490)
box.sleep(5)
client.succeed(f"git ls-remote http://box:7490/ann/demo.git refs/heads/main | grep -q {second}")
client.fail(f"git ls-remote http://box:7490/ann/demo.git refs/heads/main | grep -q {first}")
