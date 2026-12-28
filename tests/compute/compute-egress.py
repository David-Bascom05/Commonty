start_all()
for m in (lan, internet):
    m.wait_for_unit("web80.service")
    m.wait_for_open_port(80)
internet.wait_for_open_port(25)
internet.wait_for_open_port(3333)
with subtest("the rules load by themselves after a failure at boot"):
    box.wait_until_succeeds("test $(systemctl show -P NRestarts commonty-compute-firewall) -ge 3", timeout=60)
    box.fail("nft list table inet commonty-compute")
    box.succeed("touch /run/rules-may-load")
    for unit in ("firewall", "lan"):
        box.wait_until_succeeds(f"systemctl is-active commonty-compute-{unit}", timeout=30)
box.wait_for_open_port(8080)

def vm(url):
    # a hosted VM's connections are its QEMU's sockets, of its computer's own user
    return f"setpriv --reuid=62517 --regid=62517 --clear-groups curl -sS --max-time 5 -o /dev/null {url}"

# the box itself reaches everything: the rules are the VMs' alone
box.succeed("curl -sS --max-time 5 -o /dev/null http://44.10.0.7/")
box.succeed("curl -sS --max-time 5 -o /dev/null -g 'http://[2a02:1234:5678::7]/'")
box.succeed("curl -sS --max-time 5 -o /dev/null http://1.2.3.4/")

with subtest("nothing on the box listens on the host-wide vsock"):
    box.fail("lsmod | grep -q '^vhost_vsock'")
    box.fail("systemctl is-active sshd-vsock.socket")

with subtest("a VM reaches the internet"):
    box.succeed(vm("http://1.2.3.4/"))

with subtest("never the home, whatever addresses it uses"):
    box.fail(vm("http://44.10.0.7/"))
    box.fail(vm("-g 'http://[2a02:1234:5678::7]/'"))

with subtest("never the box itself, LAN or WAN"):
    # 127.0.0.1 is where the guest's 10.0.2.2 lands: QEMU connects from its own socket
    for a in ("81.2.0.5", "44.10.0.5", "127.0.0.1"):
        box.succeed(f"curl -sS --max-time 5 -o /dev/null http://{a}:8080/")
        box.fail(vm(f"http://{a}:8080/"))

with subtest("never port 25 or a mining port"):
    internet.succeed("curl -sS --max-time 5 -o /dev/null http://127.0.0.1:25/")
    box.fail(vm("http://1.2.3.4:25/"))
    box.fail(vm("http://1.2.3.4:3333/"))

with subtest("a network the box joins later is refused within seconds"):
    box.succeed("ip addr add 45.0.0.5/24 dev eth1")
    box.succeed("curl -sS --max-time 5 -o /dev/null http://45.0.0.7/")
    box.wait_until_fails(vm("http://45.0.0.7/"), timeout=30)
