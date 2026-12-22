import json, shlex

ID = "0123456789abcdef"
CONF = "/etc/commonty-compute/config.json"
GIB = 1 << 30
seq = [0]


def order(o):
    seq[0] += 1
    env = box.succeed(f"echo {shlex.quote(json.dumps(o))} | sign-order {seq[0]}").strip()
    return json.loads(box.succeed(f"echo {shlex.quote(env)} | commonty-compute-box order {CONF}"))


start_all()
box.wait_for_unit("commonty-compute.service")
# an order names its owner's keys, even for a server nobody logs in to
box.succeed("ssh-keygen -q -t ed25519 -N '' -C dana@laptop -f /root/k")
key = box.succeed("cat /root/k.pub").strip()

with subtest("a game server is made and started on Cloud Hypervisor"):
    made = order(dict(do="create", settings=dict(id=ID, name="craft", os="games", cpuMillis=1000, memory=GIB,
                       rootBytes=8 * GIB, homeBytes=GIB, where="any", nested=False, networks=[]),
                       user="dana", ssh_keys=[key]))
    assert made["engine"] == "cloud-hypervisor", made
    order(dict(do="start", id=ID))
    box.succeed("ps -eo uid,comm | grep -E '^ *62500 cloud-hyperviso'")
    box.succeed(f"zfs get -H -o value encryption tank/compute/commonty-computer-{ID} | grep -qx aes-256-gcm")
    # no virtio-serial there: the channel is the VM's own vsock
    box.fail(f"test -e /run/commonty-compute/{ID}/vm/game.sock")

with subtest("the box reaches its runner over the game channel"):
    answer = None
    for _ in range(120):
        out = box.execute(
            f"echo '{{\"do\":\"status\",\"id\":7}}' | setpriv --reuid=62500 --regid=62500 --clear-groups "
            f"timeout 20 commonty-compute-box pipe /run/commonty-compute/{ID}/vm/vsock.sock 1025 | head -1"
        )[1].strip()
        if out.startswith("{"):
            answer = json.loads(out)
            break
        box.sleep(5)
    assert answer is not None, "the runner never answered on its vsock port"
    assert answer["id"] == 7 and answer["ok"]["spec"] is False, answer
    # nothing answers on a port the guest does not serve
    box.fail(f"echo x | setpriv --reuid=62500 --regid=62500 --clear-groups timeout 20 commonty-compute-box pipe /run/commonty-compute/{ID}/vm/vsock.sock 2222")

with subtest("another computer's user cannot reach it"):
    box.fail(f"echo '{{\"do\":\"status\",\"id\":8}}' | setpriv --reuid=62501 --regid=62501 --clear-groups "
             f"timeout 20 commonty-compute-box pipe /run/commonty-compute/{ID}/vm/vsock.sock 1025")

with subtest("stop takes the VM, passt and its namespace"):
    order(dict(do="stop", id=ID))
    box.fail(f"systemctl is-active commonty-computer-{ID}.service commonty-computer-{ID}-net.service")
    box.fail(f"ip netns list | grep -q commonty-{ID}")
    box.wait_until_succeeds("! ps -eo comm | grep -qE '^(cloud-hyperviso|passt)'", timeout=30)
