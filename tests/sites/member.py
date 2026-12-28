# A member's laptop and two boxes of theirs, a repository there and a site
# made from it: what whole.py and back.py both begin with. Put before each of
# them (tests/default.nix, helpers).
import json
import time
from typing import Any, cast

boxes = {"a1": a1, "a2": a2}
about = cast(dict[str, dict[str, Any]], nix["boxes"])
owner = nix["owner"]
relay = nix["relay"]
HOST = "blog--ann.sites.example"
STORE = "/root/.local/share/commonty-storage"
env = (
    "HOME=/root COMMONTY_AGENT=/root/agent/agent.sock GIT_AUTHOR_NAME=Ann GIT_AUTHOR_EMAIL=ann@example.org"
    " GIT_COMMITTER_NAME=Ann GIT_COMMITTER_EMAIL=ann@example.org"
)
tpm = {}


def device(folder, program="commonty-storage"):
    """A device of the member's that knows both boxes: what its commands begin with"""
    run = f"COMMONTY_STORAGE_DIR={folder} {program}"
    laptop.succeed(f"echo {nix['recovery']} | {run} init --recover -", f"{run} worker {nix['workerKey']}")
    for name, b in about.items():
        vouch = tpm[name].replace("+", "-").replace("/", "_").rstrip("=")
        laptop.succeed(
            f"{run} boxes add 'net:{b['key']}?direct=http://{b['ip']}:7480&relay={relay}&tpm={vouch}'"
            f" --region {b['region']} --home {b['homeName']} --name {name}"
        )
    laptop.succeed(f"{run} sync")
    return run


for m in (cloud, laptop, *boxes.values()):
    m.start()
for name, m in boxes.items():
    m.wait_for_unit("test-tpm-key.service")
    m.wait_for_unit("test-pool.service")
    tpm[name] = m.succeed("cat /var/lib/commonty/box-key.spki").strip()
if "workers" in nix:
    # beside boxes of the release before: this release's storage Worker, which is deployed first
    cloud.succeed(f"echo {cast(dict[str, str], nix['workers'])['new']} > /run/storage-worker.version")
cloud.succeed(
    f"echo BOXES='{json.dumps({n: {'tpm': t} for n, t in tpm.items()})}' > /run/storage-worker.env",
    "systemctl start storage-worker",
)
cloud.wait_for_open_port(8787)
cloud.wait_for_open_port(8788)
for m in boxes.values():
    m.succeed("systemctl start commonty-storage")
for m in boxes.values():
    m.wait_for_open_port(7480)
device(STORE)
laptop.succeed(f"(sleep infinity | commonty-test-agent serve {STORE} ann /root/agent/agent.sock > /root/agent.log 2>&1 &)")
laptop.wait_until_succeeds("grep -q ready /root/agent.log", timeout=60)

# what the workflow the site was set up with says, run as its job runs it, and
# the files it uploads left as a finished run leaves them
laptop.succeed(
    """cat > /root/job.py <<'EOF'
import subprocess, sys, tarfile, yaml
work, out = sys.argv[1:]
job, = yaml.safe_load(open(work + "/.commonty/workflows/site.yml"))["jobs"].values()
for step in job["steps"]:
    if "run" in step:
        subprocess.run(["bash", "-e", "-c", step["run"]], cwd=work, check=True)
    elif step["uses"].startswith("actions/upload-artifact"):
        with tarfile.open(out, "w") as t:
            t.add(work + "/" + step["with"]["path"], step["with"]["name"])
EOF"""
)


def push(text):
    laptop.succeed(f"cd /root/w && echo '{text}' > page.txt && git add -A && {env} git commit -q -m '{text}' && {env} git push -q origin main")


def build(turn, pull=""):
    commit = laptop.succeed("cd /root/w && git rev-parse HEAD").strip()
    laptop.succeed(
        "rm -rf /root/job && git clone -q /root/w /root/job && python3 /root/job.py /root/job /root/run.tar",
        f"commonty-test-agent built {STORE} blog {commit} main {turn} /root/run.tar {pull}",
    )
    said = laptop.succeed(f"commonty-test-agent show {STORE} blog")
    assert said.startswith("on 2 boxes"), said


def visit(m):
    return m.execute(f"curl -s -m 5 -H 'Host: {HOST}' http://127.0.0.1:7495/")[1]


def served(m, text):
    m.wait_until_succeeds(f"curl -sf -m 5 -H 'Host: {HOST}' http://127.0.0.1:7495/ | grep -q '{text}'", timeout=60)


def kept(m):
    return m.succeed(f"cd /data/storage/o/{owner} && find sites -type f 2>/dev/null || true").split()


def repository(m):
    """The repository's own files on a box; a removed one's record of it is not one"""
    return set(m.succeed(f"cd /data/storage/o/{owner} && find . -path '*lfs*' -type f || true").split())


def first_page():
    """A repository pushed for the first time; its files on each box"""
    laptop.succeed(
        "mkdir -p /root/w && cd /root/w && git init -q -b main && git remote add origin commonty://ann/blog"
        " && printf 'mkdir -p out && cp page.txt out/index.html\\n' > build.sh"
    )
    push("the first page")
    return {n: repository(m) for n, m in boxes.items()}


def set_up():
    laptop.succeed(f"{env} commonty-cli site set-up blog --name blog --build 'sh build.sh' --output out")
    laptop.succeed(f"cd /root/w && {env} git pull -q origin main")
