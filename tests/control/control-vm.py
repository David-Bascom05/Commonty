import hashlib
import json
import shlex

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
    "mkdir -p /root/w && cd /root/w && git init -q -b main"
    " && printf '# Still running\n' > README.md && git add -A"
    f" && {env} git commit -q -m First && git remote add origin commonty://ann/demo"
    f" && {env} git push -q origin main && {env} commonty-git public demo"
)
contract = dict(id=1, digest="cc"*32, adapter="public-git-v1", release="bb"*32,
                cpu=1, memory=512, replicas=2, private=False)
config = dict(fleet="aa"*32, box_id=1, box_epoch=1, controller_epoch=1,
              controller_key="11"*32, endpoint="https://127.0.0.1:1/exchange",
              release="bb"*32, contracts=[contract])
box.succeed("mkdir -m 700 /var/lib/control")
box.succeed("printf %s " + shlex.quote(json.dumps(config)) + " > /var/lib/control/config.json")
box.succeed("printf %s " + shlex.quote("01"*32) + " > /var/lib/control/key")
box.succeed("commonty-control-agent init /var/lib/control/config.json /var/lib/control/journal.json /var/lib/control/key")
assignment = dict(id=1, box_id=1, box_epoch=1, service=1, generation=1,
                  contract="cc"*32, release="bb"*32, cpu=1, memory=512,
                  desired=True, applied=False)
plan = dict(generation=1, assignments=[assignment], stop=[], queued=[])
journal = json.loads(box.succeed("cat /var/lib/control/journal.json"))
journal.update(high_water=1, plan_digest=hashlib.sha256(json.dumps(plan).encode()).hexdigest(),
               desired=plan, owns_git=True)
box.succeed("printf %s " + shlex.quote(json.dumps(journal)) + " > /var/lib/control/journal.json")
box.systemctl("start commonty-control")
box.wait_for_open_port(7490)
client.wait_until_succeeds("curl -sf http://box:7490/api/v1/repos/ann/demo", timeout=90)
client.succeed("git clone -q http://box:7490/ann/demo.git /tmp/first")
assert "Still running" in client.succeed("cat /tmp/first/README.md")
box.wait_until_succeeds("journalctl -u commonty-control --no-pager | grep 'control unavailable'", timeout=60)
# Neither missing Cloudflare nor an agent restart stops the authorized service.
box.systemctl("restart commonty-control")
box.succeed("systemctl is-active commonty-git")
client.succeed("git clone -q http://box:7490/ann/demo.git /tmp/outage")
# Recover an interrupted local application without contacting the controller.
box.systemctl("stop commonty-git")
box.systemctl("restart commonty-control")
box.wait_for_open_port(7490)
client.succeed("git clone -q http://box:7490/ann/demo.git /tmp/recovered")
# Journal loss never silently initializes fresh replay state or stops Git.
box.systemctl("stop commonty-control")
box.succeed("mv /var/lib/control/journal.json /var/lib/control/saved.json")
box.systemctl("start commonty-control")
box.wait_until_succeeds("journalctl -u commonty-control --no-pager | grep 'authenticated recovery required'", timeout=30)
box.succeed("test ! -e /var/lib/control/journal.json && systemctl is-active commonty-git")
