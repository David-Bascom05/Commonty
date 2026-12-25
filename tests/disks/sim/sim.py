#!/usr/bin/env python3
"""A power cut at every step of enrolling a box's disks
(docs/design/testing/updates-os.md).

The box's own scripts (os/base/disks/unlock: install.sh, enrol.sh, boot.sh,
lib.sh), put together as default.nix puts them together, in a mount namespace
of their own, with the TPM, ZFS, age and the unlock service stood in for by
fake.sh. At call K of the enrolment the power is cut, or the call fails. What
was written to /boot since the last `sync` is then either all there or empty.

  unattended  the box still opens its system disk by itself at the next boot
  finishes    enrolment run again completes, and every pool opens
  recovery    once enrolled, the recovery copy opens every pool
  left-behind a data disk that is not there keeps a way in: its own recovery
              copy opens it, and it is moved to the box's key once seen
  waits       how long the boot waits between asks, over an hour in which the
              network, the unlock service or the TPM does not work

  sudo python3 tests/disks/sim/sim.py

One fault is repeatable from its line: --fault <mode>:<K>:<kept|lost>.
"""
import argparse
import hashlib
import hmac
import os
import shutil
import signal
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPTS = os.path.join(HERE, "../../../os/base/disks/unlock")
WORLD = "/run/sim"
INSIDE = "COMMONTY_SIM_NAMESPACE"
POOLS = ["tank", "data0", "data1"]
EFI = "/sys/firmware/efi/efivars"
FAKES = ["tpm2_createprimary", "tpm2_startauthsession", "tpm2_policypcr", "tpm2_flushcontext", "tpm2_create",
         "tpm2_load", "tpm2_unseal", "tpm2_sign", "tpm2_readpublic", "tpm2_nvreadpublic", "tpm2_nvundefine",
         "tpm2_nvdefine", "tpm2_nvwrite", "tpm2_nvread", "zpool", "zfs", "age", "curl", "sync", "mount",
         "umount", "udevadm", "ip", "ping", "systemd-ask-password", "systemctl"]


def enter_namespace(argv):
    flags = ["-m"] if os.geteuid() == 0 else ["-r", "-m"]
    os.environ[INSIDE] = os.readlink("/proc/self/ns/mnt")
    os.execvp("unshare", ["unshare", *flags, sys.executable, "-I", os.path.abspath(__file__), *argv])


def mount_world():
    # never outside the namespace: these hide the machine's own
    if os.environ.get(INSIDE) in (None, os.readlink("/proc/self/ns/mnt")):
        sys.exit("sim: not in a mount namespace of its own")
    for at in ["/run", "/boot", "/var/lib", "/sys/firmware"]:
        subprocess.run(["mount", "-t", "tmpfs", "tmpfs", at], check=True)
    if os.path.exists("/dev/console"):
        subprocess.run(["mount", "--bind", "/dev/null", "/dev/console"], check=True)


def write(path, data, mode=None):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data.encode() if isinstance(data, str) else data)
    if mode:
        os.chmod(path, mode)


def read(path, default=""):
    try:
        with open(path) as f:
            return f.read()
    except FileNotFoundError:
        return default


class Broken(Exception):
    def __init__(self, promise, why):
        super().__init__(f"{promise}: {why}")
        self.promise = promise


class Box:
    def __init__(self):
        for at in [WORLD, "/run/commonty"]:
            shutil.rmtree(at, ignore_errors=True)
        for name in os.listdir("/boot"):
            shutil.rmtree(f"/boot/{name}")
        shutil.rmtree("/var/lib/commonty", ignore_errors=True)
        for name in FAKES:
            write(f"{WORLD}/bin/{name}", f'#!/bin/sh\nexec sh "{HERE}/fake.sh" {name} "$@"\n', 0o755)
        for program in ["install", "enrol", "boot"]:
            text = "set -euo pipefail\n"
            if program == "boot":
                text += "WAIT=0\nGIVE_UP=600\n"
            write(f"{WORLD}/{program}.sh", text + read(f"{SCRIPTS}/lib.sh") + read(f"{SCRIPTS}/{program}.sh"))
        # booted from this partition, under Secure Boot with its own keys
        write(f"{EFI}/LoaderDevicePartUUID-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f", b"\x07\0\0\0" + "ESP".encode("utf-16-le"))
        write(f"{EFI}/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c", b"\x06\0\0\0\x01")
        write(f"{EFI}/SetupMode-8be4df61-93ca-11d2-aa0d-00e098032b8c", b"\x06\0\0\0\x00")
        os.makedirs(f"{WORLD}/loaded")
        os.makedirs(f"{WORLD}/durable")
        # the installer's pools, open under throwaway keys
        for pool in POOLS:
            write(f"{WORLD}/pools/{pool}/key", "00" * 32)
            write(f"{WORLD}/pools/{pool}/keylocation", "/dev/null")
            write(f"{WORLD}/loaded/{pool}", "")
        self.log = []
        self.unsynced = False
        if self.run("install") != 0:
            raise Broken("finishes", "the install's own step failed")

    def run(self, program):
        env = {"PATH": f"{WORLD}/bin:/usr/bin:/bin", "SIM": WORLD, "BOX": "box", "URL": "http://unlock",
               "RECOVERY": "age1recovery", "POOLS": " ".join(POOLS), "PCR_BANK": "sha256", "ALERTS": "",
               "HOME": WORLD}
        done = subprocess.run(["bash", f"{WORLD}/{program}.sh"], env=env, capture_output=True, text=True,
                              start_new_session=True, timeout=60)
        self.log.append(f"$ {program} -> {done.returncode}\n{done.stdout}{done.stderr}")
        return done.returncode

    def power_cut(self, lost):
        """what was not synced is all there, or (lost) empty; removed files stay
        removed. Whether anything was unsynced is kept: if not, the two are one
        case and only the first is run"""
        for at, _, files in os.walk("/boot"):
            for name in files:
                path = os.path.join(at, name)
                durable = f"{WORLD}/durable{path[len('/boot'):]}"
                with open(path, "rb") as f:
                    now = f.read()
                try:
                    with open(durable, "rb") as f:
                        kept = f.read()
                except FileNotFoundError:
                    kept = None
                if now != kept:
                    self.unsynced = True
                    if lost:
                        write(path, b"")

    def restart(self):
        """the box restarts and boot.sh opens its disks; whether it did"""
        shutil.rmtree("/run/commonty", ignore_errors=True)
        shutil.rmtree(f"{WORLD}/loaded")
        os.makedirs(f"{WORLD}/loaded")
        if os.path.exists(f"{WORLD}/stuck"):
            os.remove(f"{WORLD}/stuck")
        code = self.run("boot")
        if code != 0 or os.path.exists(f"{WORLD}/stuck"):
            return False
        # the data pools, from the files the unlock left (ZFS's own import)
        for pool in POOLS[1:]:
            # a pool an enrolment was cut short on stays shut until it runs again
            subprocess.run(["sh", f"{HERE}/fake.sh", "zfs", "load-key", f"{pool}/enc"],
                           env={"SIM": WORLD, "PATH": "/usr/bin:/bin"}, stderr=subprocess.DEVNULL)
        return True


def pool_key(box_key, pool):
    """write_pool_key: HKDF-SHA256, salt commonty, one block"""
    prk = hmac.new(b"commonty", bytes.fromhex(box_key), hashlib.sha256).digest()
    return hmac.new(prk, f"pool:{pool}".encode() + b"\x01", hashlib.sha256).hexdigest()


def scenario(box, mode, at, lost):
    # the install ends synced, and the box restarts into the system it wrote
    if not box.restart():
        raise Broken("unattended", "it does not open after the install")
    if at:
        os.remove(f"{WORLD}/calls")
        write(f"{WORLD}/fault", f"{mode} {at}\n")
    box.run("enrol")
    if os.path.exists(f"{WORLD}/fault"):
        os.remove(f"{WORLD}/fault")
    if os.path.exists(f"{WORLD}/power-cut"):
        os.remove(f"{WORLD}/power-cut")
        box.power_cut(lost)
    if not box.restart():
        raise Broken("unattended", "after the cut it waits for a key at the box")
    box.run("enrol")
    if not box.restart():
        raise Broken("unattended", "after enrolling again it waits for a key at the box")
    # the hourly check-in, which must say it could unlock again
    if box.run("enrol") != 0:
        raise Broken("finishes", "its check says a restart would not unlock")
    if not os.path.exists("/boot/commonty/unlock/enrolled") or os.path.exists(f"{WORLD}/nv"):
        raise Broken("finishes", "not enrolled, or the install's key is still in the TPM")
    closed = [p for p in POOLS if not os.path.exists(f"{WORLD}/loaded/{p}")]
    if closed:
        raise Broken("finishes", f"{', '.join(closed)} did not open")
    recovery = read("/boot/commonty/unlock/recovery.age").strip()
    wrong = [p for p in POOLS if len(recovery) != 64 or pool_key(recovery, p) != read(f"{WORLD}/pools/{p}/key")]
    if wrong:
        raise Broken("recovery", f"the recovery copy does not open {', '.join(wrong)}")


def side_by_side(n):
    """the faults shared out, each share in its own mounts"""
    parts = [subprocess.Popen([sys.executable, "-I", os.path.abspath(__file__), "--part", f"{i}/{n}"],
                              env={k: v for k, v in os.environ.items() if k != INSIDE},
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
             for i in range(n)]
    worst = 0
    for part in parts:
        print(part.communicate()[0], end="", flush=True)
        worst = max(worst, abs(part.returncode))
    return worst


def recovers(pool):
    """whether the pool's own recovery copy, or the box's, opens it"""
    on_disk = read(f"{WORLD}/pools/{pool}/key")
    own = read(f"/boot/commonty/unlock/recovery-{pool}.age").strip()
    whole = read("/boot/commonty/unlock/recovery.age").strip()
    return own == on_disk or (len(whole) == 64 and pool_key(whole, pool) == on_disk)


def cut_at(box, at, lost):
    """an enrolment run, the power cut at its call `at` if any"""
    if at:
        os.remove(f"{WORLD}/calls")
        write(f"{WORLD}/fault", f"power {at}\n")
    box.run("enrol")
    if os.path.exists(f"{WORLD}/fault"):
        os.remove(f"{WORLD}/fault")
    if os.path.exists(f"{WORLD}/power-cut"):
        os.remove(f"{WORLD}/power-cut")
        box.power_cut(lost)


def absent_disk(box, at, lost, back=False):
    """data1 is not there while the box enrols and comes back later; the power
    cut at call `at` of the enrolment, or (back) of the run that moves it"""
    if not box.restart():
        raise Broken("unattended", "it does not open after the install")
    write(f"{WORLD}/absent/data1", "")
    cut_at(box, 0 if back else at, lost)
    if not box.restart():
        raise Broken("unattended", "with a disk away it waits for a key at the box")
    box.run("enrol")
    if not recovers("data1"):
        raise Broken("left-behind", "nothing kept opens the disk that was away")
    if not os.path.exists("/boot/commonty/unlock/enrolled"):
        raise Broken("finishes", "a disk away keeps the box from enrolling")
    keys = {read(f"{WORLD}/pools/data1/key"), pool_key(read("/boot/commonty/unlock/recovery.age").strip(), "data1")}
    for name in os.listdir("/boot/commonty/unlock"):
        if not name.startswith("recovery") and any(k in read(f"/boot/commonty/unlock/{name}", "") for k in keys):
            raise Broken("left-behind", f"{name} holds a key of the disk that was away")
    # the disk is back: at the next boot, then the hourly run
    os.remove(f"{WORLD}/absent/data1")
    if not box.restart():
        raise Broken("unattended", "with the disk back it waits for a key at the box")
    if back and not at:
        os.remove(f"{WORLD}/calls")
    cut_at(box, at if back else 0, lost)
    if back and not at:
        box.moving = int(read(f"{WORLD}/calls"))
    if back and at:
        if not box.restart():
            raise Broken("unattended", "after a cut while moving the disk it waits for a key")
        if not recovers("data1"):
            raise Broken("left-behind", "nothing kept opens the disk after a cut while moving it")
        box.run("enrol")
    if not os.path.exists(f"{WORLD}/loaded/data1"):
        raise Broken("left-behind", "the disk that came back did not open")
    if not box.restart() or not os.path.exists(f"{WORLD}/loaded/data1"):
        raise Broken("left-behind", "the disk that came back does not open at the next boot")
    if any(n.startswith(("left-", "recovery-")) for n in os.listdir("/boot/commonty/unlock")):
        raise Broken("left-behind", "it is still named as away")
    whole = read("/boot/commonty/unlock/recovery.age").strip()
    if pool_key(whole, "data1") != read(f"{WORLD}/pools/data1/key"):
        raise Broken("recovery", "the recovery copy does not open data1")


def waits(weather, tpm_fails=False):
    """an enrolled box boots, `weather` by its clock: whether it opened within
    the hour, its waits, and how often it asked the TPM for its half"""
    box = Box()
    box.restart()
    box.run("enrol")
    text = read(f"{WORLD}/boot.sh").replace("WAIT=0\n", "WAIT=30\ntrap 'read -r SECONDS <\"$SIM/clock\"' DEBUG\n", 1)
    write(f"{WORLD}/boot.sh", text)
    write(f"{WORLD}/clock", "0\n")
    write(f"{WORLD}/weather", "".join(f"{until} {code} {takes}\n" for until, code, takes in weather))
    if tpm_fails:
        write(f"{WORLD}/tpm-fails", "")
    opened = box.restart()
    return opened, [int(w) for w in read(f"{WORLD}/waits").split()], len(read(f"{WORLD}/tpm-fails").splitlines())


def hour(first, takes=0, slower=True):
    """the waits of an hour with no answer: `first`, then WAIT, and slower and
    slower after the fourth where nothing answers"""
    out, at, pause = [], 0, 30
    while at < 3600:
        n = len(out) - len(first)
        if slower and n >= 4:
            pause = min(pause * 2, 300)
        out.append(first[len(out)] if n < 0 else pause)
        at += out[-1] + takes
    return out


def all_waits():
    down = 9999
    for name, asked, want in [
        ("the address comes a moment after the first ask", ([(1, "000", 0)],), (True, [2], 0)),
        ("no network for an hour", ([(down, "000", 0)],), (False, hour([2, 2, 2]), 0)),
        ("a network that swallows every ask", ([(down, "000", 20)],), (False, hour([], takes=20), 0)),
        ("the service answers with an error", ([(down, "500", 0)],), (False, hour([], slower=False), 0)),
        ("the TPM fails", ([], True), (False, hour([]), len(hour([])))),
    ]:
        got = waits(*asked)
        if got != want:
            sys.exit(f"sim: waits, {name}: opened, waits, asks of a failing TPM: {got}; wanted {want}")
        print(f"waits, {name}: {'opens' if got[0] else 'an hour'} after {len(got[1])}: {' '.join(map(str, got[1][:10]))}")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--fault", help="one fault, as power:12:lost")
    p.add_argument("--log", action="store_true")
    p.add_argument("--part", help="one of the side by side runs, as 0/4")
    args = p.parse_args()
    if not args.fault and not args.part:
        sys.exit(side_by_side(os.cpu_count() or 1))
    if INSIDE not in os.environ:
        enter_namespace(sys.argv[1:])
    mount_world()

    if args.part and args.part.startswith("0/"):
        all_waits()
    box = Box()
    try:
        scenario(box, None, 0, False)
    except Broken as why:
        sys.exit(f"sim: with no fault at all: {why}\n" + "\n".join(box.log))
    # the calls the undisturbed enrolment makes
    box = Box()
    box.restart()
    os.remove(f"{WORLD}/calls")
    box.run("enrol")
    calls = int(read(f"{WORLD}/calls"))
    # and one with a disk away
    box = Box()
    try:
        absent_disk(box, 0, False, back=True)
    except Broken as why:
        sys.exit(f"sim: a disk away, no fault: {why}\n" + "\n".join(box.log))

    moving = box.moving
    if args.fault:
        mode, at, unsynced = args.fault.split(":")
        faults = [(mode, int(at), unsynced == "lost")]
    else:
        # lost None: kept, then lost too if the cut found anything unsynced
        faults = [("fail", k, False) for k in range(1, calls + 1)]
        faults += [("power", k, None) for k in range(1, calls + 1)]
        # the same cuts with a data disk away, and while the disk that came
        # back is moved
        faults += [("away", k, None) for k in range(1, calls + 1)]
        faults += [("back", k, None) for k in range(1, moving + 1)]
    if args.part:
        part, of = map(int, args.part.split("/"))
        faults = faults[part::of]
    found = {}
    tried = 0
    while faults:
        mode, at, lost = faults.pop(0)
        box = Box()
        try:
            if mode in ("away", "back"):
                absent_disk(box, at, bool(lost), back=mode == "back")
            else:
                scenario(box, mode, at, bool(lost))
        except Broken as why:
            hit = read(f"{WORLD}/hit").strip()
            line = f"--fault {mode}:{at}:{'lost' if lost else 'kept'}"
            found.setdefault((why.promise, mode, hit), (str(why), line))
        tried += 1
        if lost is None and box.unsynced:
            faults.insert(0, (mode, at, True))
        if args.fault and args.log:
            print("\n".join(box.log))
    for (_, mode, hit), (why, line) in sorted(found.items()):
        print(f"BROKEN {why}\n  {mode} at `{hit}`; again with: {line}")
    print(f"enrolment: {tried} faults tried, {len(found)} broke a promise")
    sys.exit(1 if found else 0)


if __name__ == "__main__":
    signal.signal(signal.SIGINT, signal.SIG_DFL)
    main()
