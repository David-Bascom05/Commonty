import json
import shlex

start_all()
box.wait_for_unit("multi-user.target")
client.wait_for_unit("multi-user.target")
store = "HOME=/root COMMONTY_STORAGE_DIR=/root/device"
env = "HOME=/root COMMONTY_AGENT=/root/agent/agent.sock GIT_AUTHOR_NAME=Ann GIT_AUTHOR_EMAIL=ann@example.org GIT_COMMITTER_NAME=Ann GIT_COMMITTER_EMAIL=ann@example.org"
box.succeed(f"{store} commonty-storage init --name laptop")
box.succeed(f"{store} commonty-storage boxes add /var/lib/store --region r --home h --name box")
# the device answers git through its agent, as the app does (git-vm.py)
box.succeed("(sleep infinity | commonty-test-agent serve /root/device ann /root/agent/agent.sock > /root/agent.log 2>&1 &)")
box.wait_until_succeeds("grep -q ready /root/agent.log", timeout=60)
owner = box.succeed("commonty-test-agent owner /root/device").strip()
box.succeed(f"echo 'ann {owner}' > /var/lib/names")
box.succeed(
    "mkdir -p /root/w && cd /root/w && git init -q -b main"
    " && printf '# Still running\n' > README.md && git add -A"
    f" && {env} git commit -q -m First && git remote add origin commonty://ann/demo"
    f" && {env} git push -q origin main && {env} commonty-cli git public demo"
)
resources = dict(cpu_millis=100, memory_bytes=512 * 1024 * 1024, scratch_bytes=0, named=[])
contract = dict(
    schema=2, id=1, adapter="PublicGit", mode="Replicated", resources=resources,
    architectures=["x86_64"], capabilities=[], dependencies=[], data="PublicVerified",
    verifier="ContentDigest",
    scaling=dict(minimum=1, maximum=4, demand_per_instance=100, trusted_ingress=True),
    readiness=dict(path="/ready", digest=None, needs_data=False), effect="Pure",
    safe_overlap=True, checkpoint_format=None, state_format=1, compatible_state=[1],
    required_features=[],
)
config = dict(
    schema=2, fleet="aa" * 32, box_id=1, box_epoch=1, controller_epoch=1,
    controller_key="11" * 32, endpoint="https://127.0.0.1:1", box_name="box",
    release_keys=[], contracts=[contract], capabilities=[], architecture="x86_64",
    service_origin="",
    # which replicated services the boxes placed here: storage writes it
    # (commonty_storage_net::copies), the agent starts and stops them
    copies_file="/var/lib/control/fleet-copies.json",
    capacity=dict(cpu_millis=4000, memory_bytes=4 << 30, scratch_bytes=8 << 30, named=[]),
    headroom=dict(cpu_millis=500, memory_bytes=1 << 30, scratch_bytes=1 << 30, named=[]),
)
box.succeed("mkdir -m 700 /var/lib/control")
box.succeed("printf %s " + shlex.quote(json.dumps(config)) + " > /var/lib/control/config.json")
box.succeed("printf %s " + shlex.quote("01" * 32) + " > /var/lib/control/key")
box.succeed("commonty-control-agent init /var/lib/control/config.json /var/lib/control/journal.json /var/lib/control/key")
# a plan the controller signed and the agent accepted before Cloudflare went away
assignment = dict(
    id=1, service=1, box_id=1, box_epoch=1, generation=1, contract="cc" * 32,
    release="bb" * 32, resources=resources, desired=True, applied=False, ready=False,
    reservation="Allocated", job=None,
)
plan = dict(release_descriptor="bb" * 32, report_sequence=0, epoch=1,
            assignments=[assignment], stops=[], events=[])
journal = json.loads(box.succeed("cat /var/lib/control/journal.json"))
journal.update(desired=plan)
box.succeed("printf %s " + shlex.quote(json.dumps(journal)) + " > /var/lib/control/journal.json")
# the boxes placed public Git here (storage's decision, docs/design/
# addresses.md): the agent runs it, with Cloudflare away; the plan above
# names it too, but a plan never starts a replicated service by itself
box.succeed('printf \'{"run": ["git"], "at": %s}\' "$(date +%s)" > /var/lib/control/fleet-copies.json')
box.systemctl("start commonty-control")
box.wait_for_open_port(7490)
client.wait_until_succeeds("curl -sf http://box:7490/api/v1/repos/ann/demo", timeout=90)
client.succeed("git clone -q http://box:7490/ann/demo.git /tmp/first")
assert "Still running" in client.succeed("cat /tmp/first/README.md")
box.wait_until_succeeds("journalctl -u commonty-control --no-pager | grep 'control reconnect'", timeout=60)
# Neither missing Cloudflare nor an agent restart stops the authorized service.
box.systemctl("restart commonty-control")
box.succeed("systemctl is-active commonty-git")
client.succeed("git clone -q http://box:7490/ann/demo.git /tmp/outage")
# Recover an interrupted local application without contacting the controller
# (the boxes' decision, kept fresh as storage keeps it).
box.systemctl("stop commonty-git")
box.succeed('printf \'{"run": ["git"], "at": %s}\' "$(date +%s)" > /var/lib/control/fleet-copies.json')
box.systemctl("restart commonty-control")
box.wait_for_open_port(7490)
client.succeed("git clone -q http://box:7490/ann/demo.git /tmp/recovered")
# Journal loss never silently initializes fresh replay state or stops Git.
box.systemctl("stop commonty-control")
box.succeed("mv /var/lib/control/journal.json /var/lib/control/saved.json")
box.systemctl("start commonty-control")
box.wait_until_succeeds("journalctl -u commonty-control --no-pager | grep 'authenticated recovery required'", timeout=30)
box.succeed("test ! -e /var/lib/control/journal.json && systemctl is-active commonty-git")

# The boxes place it elsewhere: the agent stops it here, with no controller
box.succeed('printf \'{"run": [], "at": %s}\' "$(date +%s)" > /var/lib/control/fleet-copies.json')
box.succeed("mv /var/lib/control/saved.json /var/lib/control/journal.json")
box.systemctl("restart commonty-control")
box.wait_until_fails("systemctl is-active commonty-git", timeout=60)

# The box boots back into the released 0.46 on its own, after the controller
# let go of its placement (docs/design/addresses.md, Mixed releases). That
# agent hears no plan then; it reads the journal this one wrote, and the last
# placement kept there starts Git again.
box.systemctl("stop commonty-control")
journal = json.loads(box.succeed("cat /var/lib/control/journal.json"))
assert "copies_file" not in journal["installed"], "0.46 refuses a journal with a setting it does not know"
journal["desired"].update(assignments=[dict(assignment, desired=False)], stops=[])
journal["applied"] = {}
box.succeed("printf %s " + shlex.quote(json.dumps(journal)) + " > /var/lib/control/journal.json")
older = {k: v for k, v in config.items() if k != "copies_file"}
box.succeed("printf %s " + shlex.quote(json.dumps(older)) + " > /var/lib/control/older.json")
box.fail("systemctl is-active commonty-git")
box.succeed(
    "systemd-run --unit older-control --setenv=PATH=$PATH "
    "/etc/older-agent run /var/lib/control/older.json /var/lib/control/journal.json /var/lib/control/key"
)
box.wait_until_succeeds("systemctl is-active commonty-git", timeout=60)
box.wait_for_open_port(7490)
client.succeed("git clone -q http://box:7490/ann/demo.git /tmp/back")
box.succeed("systemctl is-active older-control")

# And forward again: this agent takes that journal, runs nothing by the plan
# in it, and goes by the boxes' decision alone.
box.systemctl("stop older-control")
box.succeed('printf \'{"run": ["git"], "at": %s}\' "$(date +%s)" > /var/lib/control/fleet-copies.json')
box.systemctl("start commonty-control")
box.wait_until_succeeds("journalctl -u commonty-control --no-pager -o cat | tail -5 | grep 'copies: PublicGit started'", timeout=60)
box.succeed("systemctl is-active commonty-git")
box.succeed('printf \'{"run": [], "at": %s}\' "$(date +%s)" > /var/lib/control/fleet-copies.json')
box.wait_until_fails("systemctl is-active commonty-git", timeout=60)
