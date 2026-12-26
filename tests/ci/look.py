# Run by a job as root in its VM (ci-reach): everything it finds there must be
# its own. Prints each look, and fails on the first thing that is the box's.
import glob
import json
import os
import socket
import sys

engine, machine = sys.argv[1], sys.argv[2].encode()
problems = []


def look(what, ok, found=""):
    print(("ok: " if ok else "FOUND: ") + what, found if not ok else "")
    if not ok:
        problems.append(what)


def read(path, most=1 << 20):
    try:
        with open(path, "rb") as f:
            return f.read(most)
    except OSError:
        return b""


# Storage: its own disk, the source and (Cloud Hypervisor) the request, the two read-only
disks = {os.path.basename(d): read(d + "/ro").strip() for d in glob.glob("/sys/block/vd*")}
want = {"vda": b"0", "vdb": b"1", "vdc": b"1"} if engine == "cloud-hypervisor" else {"vda": b"0", "vdb": b"1"}
look("only its own disks, what it was given read-only", disks == want, disks)
others = [d for d in os.listdir("/sys/block") if not d.startswith(("vd", "loop", "ram", "zram", "dm-"))]
look("no other device", not others, others)
for disk in ("vdb", "vdc"):
    if disk in disks:
        try:
            with open("/dev/" + disk, "r+b", buffering=0) as f:
                f.write(b"x" * 512)
            look(f"{disk} cannot be written", False)
        except OSError:
            look(f"{disk} cannot be written", True)
shared = [m for m in read("/proc/mounts").decode().splitlines() if m.split()[2] in ("9p", "virtiofs", "nfs", "nfs4", "cifs", "vboxsf")]
look("no folder of the box", not shared, shared)
look("no cache it was not given", not os.path.ismount("/var/cache/commonty"))

# Network: one way out, IPv4, and no answer from the engine's own resolver
cards = [n for n in os.listdir("/sys/class/net") if os.path.exists(f"/sys/class/net/{n}/device")]
look("one network card", len(cards) == 1, cards)
routes = [r for r in read("/proc/net/ipv6_route").decode().splitlines() if r.split()[0] == "0" * 32 and r.split()[-1] != "lo"]
look("no way out over IPv6", not routes, routes)
question = bytes.fromhex("000101000001000000000000") + b"\x07example\x07invalid\0" + bytes.fromhex("00010001")
for ip in ("10.0.2.3", "10.0.2.2", "192.168.1.7"):
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.settimeout(2)
    try:
        s.connect((ip, 53))
        s.send(question)
        look(f"no names from {ip}", False, s.recv(512))
    except OSError:
        look(f"no names from {ip}", True)

# The way to the box beside the network: its result's, and no other
if engine == "cloud-hypervisor":
    answered = []
    for port in (22, 80, 1024, 1025, 1026, 1028, 7480, 9999):
        s = socket.socket(socket.AF_VSOCK)
        s.settimeout(1)
        try:
            s.connect((socket.VMADDR_CID_HOST, port))
            answered.append(port)
        except OSError:
            pass
        s.close()
    look("no other way to the box", not answered, answered)

# Secrets: what it was given is this job's alone
if engine == "cloud-hypervisor":
    raw = read("/dev/vdc", 4 << 20)
    request = json.loads(raw[512 : 512 + int.from_bytes(raw[8:16], "little")])
else:
    request = json.loads(read("/sys/firmware/qemu_fw_cfg/by_name/opt/commonty/ci-request/raw", 4 << 20))
mine = {"signed_input", "assignment", "input_digest", "source_length", "source_key", "output_key", "secrets", "image"}
look("the request holds this job's keys and nothing more", set(request) == mine, sorted(set(request) ^ mine))
look("no secret it did not name", request["secrets"] == {}, list(request["secrets"]))
told = [p for p in glob.glob("/sys/class/dmi/id/*") + ["/proc/cmdline", "/etc/machine-id"] if machine in read(p).replace(b"-", b"").lower()]
look("not told which machine the box is", not told, told)
theirs = [p for p in ("/data/ci", "/data/ci-disks", "/data/ci-caches", "/data/storage", "/run/commonty-ci", "/var/lib/commonty", "/var/lib/commonty-ci-private", "/etc/commonty-ci/config.json", "/run/secrets") if os.path.exists(p)]
look("no folder a box has", not theirs, theirs)
sys.exit(bool(problems))
