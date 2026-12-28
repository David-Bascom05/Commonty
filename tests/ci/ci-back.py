import json
import shlex

WORKFLOW = """name: isolation
on: push
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - run: |
          test ! -e /data/ci
          cat said.txt > artifact.txt
      - uses: actions/upload-artifact@0000000000000000000000000000000000000000
        with:
          name: proof
          path: artifact.txt
"""
KEPT = "/var/lib/commonty-ci-private"


def job(name, image):
    """A push's job from the owner's app to the opened result, in the image of the release that runs"""
    root, git = f"/tmp/{name}", "git -C /tmp/source -c user.name=fixture -c user.email=fixture@example.invalid"
    box.succeed(
        f"mkdir -p {root} && echo {name} > /tmp/source/said.txt && {git} add . && {git} commit -q -m {name}",
        f"commonty-ci-fixture private-send {root} /tmp/source nixos",
        f"timeout 600 commonty-control-agent private-run {root}/notice.json {root}/store > {root}/report.json",
    )
    report = json.loads(box.succeed(f"cat {root}/report.json"))
    assert report["state"] == "candidate", report
    ran = box.succeed(f"commonty-ci-fixture private-check {root}").strip()
    wanted = next(iter(json.loads(box.succeed(f"cat {image}"))))
    assert ran == f"ran on {wanted}", (ran, wanted)
    # nothing of the job stays on the box's disk
    assert box.succeed("zfs list -H -o name -r tank/data").split() == sets, "a job left its disk"


def become(system):
    status, out = box.execute(f"{system}/bin/switch-to-configuration test 2>&1")
    print(out)
    box.succeed("systemctl restart commonty-ci-transport")
    assert box.succeed("readlink -f /run/current-system").strip() == system, (status, out)
    assert kept() == keys, "the box's CI keys changed"


def kept():
    return box.succeed(f"cd {KEPT} && find . -type f -name '*key*' -exec sha256sum {{}} + | sort")


box.start()
box.wait_for_unit("multi-user.target")
box.succeed("test -c /dev/kvm")
box.wait_for_unit("commonty-ci-transport.service")
now = int(box.succeed("date +%s"))
box.succeed(
    f"install -D -m 0644 {nix['list']} /var/lib/commonty-ci-installed/images.json",
    f"echo {shlex.quote(json.dumps({'key': nix['owner'], 'version': 1, 'box_epoch': 2, 'at': now}))} > {KEPT}/owner-key",
    "mkdir -p /tmp/source/.commonty/workflows && git -C /tmp/source init -q -b main",
    f"printf %s {shlex.quote(WORKFLOW)} > /tmp/source/.commonty/workflows/check.yml",
)
keys = kept()
assert len(keys.splitlines()) > 1, keys
sets = box.succeed("zfs list -H -o name -r tank/data").split()

with subtest("on this release: a job ends green"):
    job("first", nix["imageThis"])

with subtest("back on the release before: a job ends green there"):
    become(nix["before"])
    job("second", nix["imageBefore"])

with subtest("forward again: a job ends green, and the first one's result still opens"):
    become(nix["this"])
    job("third", nix["imageThis"])
    box.succeed("commonty-ci-fixture private-check /tmp/first")
