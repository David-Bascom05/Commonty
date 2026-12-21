# The Commonty USB boots on UEFI firmware with Secure Boot on (Microsoft's keys
# enrolled) or off, as a stick in a USB port, reaches the restore screen, and
# shuts down having written nothing to the stick (usb_writes_nothing_in_restore_mode).
#   boot.py <image> <qemu-system-x86_64> <OVMF_CODE> <OVMF_VARS> <on|off> <work dir>
import hashlib
import json
import os
import shutil
import socket
import subprocess
import sys
import time

image, qemu, code, vars_, secure, work = sys.argv[1:7]
READY = "commonty-usb: restore screen up"
# with Secure Boot on, Ubuntu's kernel locks itself down too
WANT = {
    "on": "(Secure Boot on, lockdown none [integrity] confidentiality)",
    "off": "(Secure Boot off, lockdown [none] integrity confidentiality)",
}[secure]


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while chunk := f.read(1 << 20):
            h.update(chunk)
    return h.hexdigest()


def fail(why, serial):
    print(f"FAIL ({secure}): {why}")
    if os.path.exists(serial):
        print(open(serial, errors="replace").read()[-6000:])
    sys.exit(1)


stick = os.path.join(work, "stick.img")
nvram = os.path.join(work, "vars.fd")
serial = os.path.join(work, "serial.log")
qmp_path = os.path.join(work, "qmp.sock")
shutil.copyfile(image, stick)
shutil.copyfile(vars_, nvram)
os.chmod(stick, 0o644)
os.chmod(nvram, 0o644)
before = sha256(stick)

vm = subprocess.Popen(
    [
        qemu,
        "-machine", "q35,smm=on,accel=kvm:tcg",
        "-global", "driver=cfi.pflash01,property=secure,value=on",
        "-m", "3072",
        "-smp", "2",
        "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={code}",
        "-drive", f"if=pflash,format=raw,unit=1,file={nvram}",
        "-device", "qemu-xhci,id=xhci",
        "-drive", f"if=none,id=stick,format=raw,file={stick}",
        "-device", "usb-storage,bus=xhci.0,drive=stick,removable=on",
        "-vga", "std",
        "-display", "none",
        "-nic", "none",
        "-serial", f"file:{serial}",
        "-qmp", f"unix:{qmp_path},server=on,wait=off",
    ]
)

deadline = time.time() + 600
log = ""
while time.time() < deadline:
    if vm.poll() is not None:
        fail(f"the machine stopped (exit {vm.returncode})", serial)
    if os.path.exists(serial):
        log = open(serial, errors="replace").read()
        if READY in log:
            break
        for bad in ["Kernel panic", "You are in emergency mode", "Failed to start Copy the system", "error: "]:
            if bad in log:
                vm.kill()
                fail(f"saw {bad!r}", serial)
    time.sleep(2)
else:
    vm.kill()
    fail("no restore screen in 10 minutes", serial)

if WANT not in log:
    vm.kill()
    fail(f"the machine did not say {WANT!r}", serial)
print(f"ok ({secure}): {WANT}, and the restore screen is up")

# a clean shutdown, as the person pulling the power button would ask for
s = socket.socket(socket.AF_UNIX)
s.connect(qmp_path)
f = s.makefile("rw")
f.readline()
for cmd in ["qmp_capabilities", "system_powerdown"]:
    f.write(json.dumps({"execute": cmd}) + "\n")
    f.flush()
    f.readline()
try:
    vm.wait(timeout=180)
except subprocess.TimeoutExpired:
    vm.kill()
    fail("did not shut down", serial)

after = sha256(stick)
if after != before:
    fail(f"the stick changed: {before} became {after}", serial)
print(f"ok ({secure}): the stick is byte for byte as written ({before})")
