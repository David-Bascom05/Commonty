import json, shlex

def waiting(check, timeout):
    try:
        box.wait_until_succeeds(check, timeout=timeout)
    except Exception:
        print(box.execute("tail -n 40 /root/ctl.log /root/public-run.log /root/report.json; ps -eo pid,args | grep -E 'commonty|ci-fixture|public-fixture' ; ss -ltnp")[1])
        raise

box.start()
box.wait_for_unit("multi-user.target")
box.succeed("test -c /dev/kvm")
box.wait_for_unit("commonty-ci-transport.service")

# the device publishes a public repository into the box's store
store = "HOME=/root COMMONTY_STORAGE_DIR=/root/device"
env = ("HOME=/root COMMONTY_AGENT=/root/agent/agent.sock GIT_AUTHOR_NAME=Ann GIT_AUTHOR_EMAIL=ann@example.org"
       " GIT_COMMITTER_NAME=Ann GIT_COMMITTER_EMAIL=ann@example.org")
box.succeed(f"{store} commonty-storage init --name laptop")
box.succeed(f"{store} commonty-storage boxes add /var/lib/store --region r --home h --name box")
box.succeed("mkdir -p /root/agent && (sleep infinity | commonty-test-agent serve /root/device ann /root/agent/agent.sock > /root/agent.log 2>&1 &)")
box.wait_until_succeeds("grep -q ready /root/agent.log", timeout=60)
workflow = """name: public
on: push
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - run: echo 'public job ran'
"""
box.succeed("mkdir -p /root/w/.commonty/workflows && printf %s " + shlex.quote(workflow) + " > /root/w/.commonty/workflows/check.yml")
box.succeed(f"cd /root/w && git init -q -b main && git add -A && {env} git commit -q -m First"
            f" && git remote add origin commonty://ann/demo && {env} git push -q origin main")
box.succeed(f"{env} commonty-cli git public demo")
space = box.succeed("commonty-test-agent owner /root/device").strip()

# the controller, and the box's agent: never claimed, it publishes its CI
# record and waits for a public notice
box.succeed("(commonty-ci-public-fixture controller /root/ctl > /root/ctl.out 2> /root/ctl.log &)")
box.wait_until_succeeds("grep -q 'controller ready' /root/ctl.out", timeout=60)
account = box.succeed("cat /root/ctl/account").strip()
pins = json.loads(box.succeed("commonty-ci-fixture pins"))
resources = dict(cpu_millis=2000, memory_bytes=4294967296, scratch_bytes=68719476736, named=[])
config = dict(schema=2, fleet=pins["fleet"], box_id=1, box_epoch=2, controller_epoch=1, controller_key=pins["controller"],
              endpoint="http://127.0.0.1:8790", box_name="box", release_keys=[], contracts=[], capabilities=[],
              architecture="x86_64", storage_dir="/var/lib/store", capacity=resources,
              headroom=dict(cpu_millis=0, memory_bytes=0, scratch_bytes=0, named=[]))
box.succeed("printf %s " + shlex.quote(json.dumps(config)) + " > /root/box.json && printf %s " + "09" * 32 + " > /root/box-key")
release = "77" * 32
box.succeed(f"(commonty-control-agent public-run /root/box.json /root/box-key {release} > /root/report.json 2> /root/public-run.log &)")
waiting("grep -q 'ci-transport ok' /root/ctl.log", 60)

# the device: submitted, placed, sent
box.succeed(f"commonty-ci-public-fixture public-send /root/pub /var/lib/store {space} /root/w {account}")
waiting("jq -e '.state == \"candidate\"' /root/report.json", 900)
# the results and the box's check, read back from the store and opened
print(box.succeed(f"commonty-ci-public-fixture public-check /root/pub /var/lib/store {space}"))
# what went through the store is sealed: the job's log words are in no byte
box.fail("grep -r -q 'run_finished' /var/lib/store")
