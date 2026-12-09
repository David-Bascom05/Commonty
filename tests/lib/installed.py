# Installing a box in a test (tests/lib/installed.nix)
import json
import shlex
import shutil

INSTALL = (
    "commonty install --name box root@installer -i /etc/admin-key --repo /tmp/fleet "
    "--only-install"
)
SYSTEM = "/dev/disk/by-id/virtio-system"
DATA = "/dev/disk/by-id/virtio-data"
DATA_DISKS = " ".join(f"--data-disk /dev/disk/by-id/virtio-{s}" for s in nix.get("serials", ["data"]))


def zfs_partition(installer, disk, label):
    """the random id the install gave the disk's zfs partition, as the machine has it"""
    found = installer.succeed(f"lsblk -nro PARTLABEL,PARTUUID {disk}").split("\n")
    ids = [line.split()[1] for line in found if line.split()[:1] == [label]]
    assert len(ids) == 1, found
    return f"/dev/disk/by-partuuid/{ids[0]}"


def fingerprint(installer):
    """what the installer's screen shows"""
    return installer.succeed("ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub").split()[1]


def ready(laptop, installer):
    laptop.start()
    installer.start()
    installer.wait_for_unit("sshd.service")
    installer.wait_for_open_port(22)
    laptop.wait_for_unit("multi-user.target")
    # a box installed before keeps its id: the test's system was built with it
    laptop.succeed(
        "mkdir -p /tmp/fleet/fleet/boxes",
        "echo "
        + shlex.quote(json.dumps(nix["facts"]))
        + " > /tmp/fleet/fleet/boxes/box.json",
    )


def install(laptop, installer):
    laptop.succeed(
        f"cd /tmp && {INSTALL} --fingerprint {fingerprint(installer)} "
        f"--system-disk {SYSTEM} {DATA_DISKS} --test-machine --yes "
        f"--store-paths {nix['disko']} {nix['toplevel']} >&2",
        timeout=900,
    )


def move_to(installer, box):
    """the same machine, restarted without the installer: its disks and TPM"""
    installer.shutdown()
    carry(installer, box)


def carry(installer, box):
    """what a machine that is off keeps"""
    for name in [f"empty{i}.qcow2" for i in range(1 + len(nix.get("serials", ["data"])))]:
        shutil.copy(installer.state_dir / name, box.state_dir / name)
    shutil.copytree(
        installer.state_dir / "installer-swtpm",
        box.state_dir / "box-swtpm",
        ignore=shutil.ignore_patterns("socket*", "pid"),
        dirs_exist_ok=True,
    )


def first_boot(box):
    """it makes its Secure Boot keys, enrols them and restarts by itself"""
    box.start(allow_reboot=True)
    box.connect()
    box.connected = False
    box.connect()
    box.wait_for_unit("multi-user.target")


SERVICE = "--url http://192.168.1.250:8000 --key /etc/admin-key --repo /tmp/fleet"


def admin(laptop, order):
    """an order to the unlock service, signed with the admin's key"""
    return laptop.succeed(f"commonty unlock {order} {SERVICE}")


def enrol(laptop, box):
    """`commonty enrol`, with the admin publishing the box's key"""
    find = "ip -4 -o addr show | grep -o '192.168.1.1[0-9][0-9]'"
    address = box.wait_until_succeeds(find, timeout=120).split()[0]
    shown = box.succeed("ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub").split()[1]
    laptop.succeed(
        f"(commonty enrol box admin@{address} -i /etc/admin-key --fingerprint {shown} "
        "--repo /tmp/fleet --known-hosts /tmp/box-known "
        "> /tmp/enrol.log 2>&1; echo $? > /tmp/enrol.done) >&2 &"
    )
    laptop.wait_until_succeeds(
        "test -s /tmp/fleet/fleet/boxes/box.key || test -e /tmp/enrol.done", timeout=120
    )
    laptop.succeed("test -s /tmp/fleet/fleet/boxes/box.key || { cat /tmp/enrol.log; false; }")
    admin(laptop, "publish")
    laptop.wait_until_succeeds("test -s /tmp/enrol.done", timeout=400)
    laptop.succeed("grep -qx 0 /tmp/enrol.done || { cat /tmp/enrol.log; false; }")
