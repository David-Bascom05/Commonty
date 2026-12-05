import json

start_all()
box.wait_for_unit("multi-user.target")
client.wait_for_unit("multi-user.target")

env = "HOME=/root COMMONTY_STORAGE_DIR=/root/device GIT_AUTHOR_NAME=Ann GIT_AUTHOR_EMAIL=ann@example.org GIT_COMMITTER_NAME=Ann GIT_COMMITTER_EMAIL=ann@example.org"
box.succeed(f"{env} commonty-storage init --name laptop")
box.succeed(f"{env} commonty-storage boxes add /var/lib/store --region r --home h --name box")
box.succeed(f"{env} commonty-git name ann")
owner = box.succeed(f"{env} commonty-git owner").strip()
box.succeed(f"echo 'ann {owner}' > /var/lib/names")

box.succeed(
    f"mkdir -p /root/w && cd /root/w && git init -q -b main"
    " && printf '# Demo\\nServed from a VM.\\n' > README.md"
    f" && git add -A && {env} git commit -q -m First"
    f" && git remote add origin commonty://ann/demo && {env} git push -q origin main"
)
box.succeed(f"{env} commonty-git describe demo --description 'A demo in a VM'")
box.succeed(f"{env} commonty-git public demo")
first = box.succeed("cd /root/w && git rev-parse HEAD").strip()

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
