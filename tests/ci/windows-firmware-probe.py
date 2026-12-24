"""Scratch: does the Windows job's firmware get to its boot manager on this CPU?

The job's machine (core/ci/executor/src/vm.rs, launch_windows) with empty
disks: the firmware says "BdsDxe:" on the serial port once it looks for
something to boot. A guest that hangs before never says it
"""
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time

QEMU, CODE, VARS, SWTPM, ACCEL = sys.argv[1:6]
CPU = ("host,-vmx,-svm,hv-relaxed,hv-vapic,hv-spinlocks=0x1fff,hv-vpindex,hv-runtime,hv-time,"
       "hv-synic,hv-stimer,hv-frequencies,hv-tlbflush,hv-ipi") if ACCEL == "kvm" else "max"


def monitor(path, command):
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(10)
        s.connect(path)
        out = b""
        while not out.endswith(b"(qemu) "):
            out += s.recv(65536)
        s.sendall(command.encode() + b"\n")
        out = b""
        while not out.endswith(b"(qemu) "):
            out += s.recv(65536)
    return out.decode(errors="replace")


def boot(name, cpu="", extra=(), smp="2", wait=90, chip="tpm-crb"):
    d = tempfile.mkdtemp()
    shutil.copy(VARS, f"{d}/vars.fd")
    os.chmod(f"{d}/vars.fd", 0o600)
    os.mkdir(f"{d}/tpm")
    tpm = subprocess.Popen([SWTPM, "socket", "--tpm2", "--tpmstate", f"dir={d}/tpm", "--ctrl",
                            f"type=unixio,path={d}/sock", "--flags", "startup-clear",
                            "--log", f"file={d}/tpm.log,level=20"])
    while not os.path.exists(f"{d}/sock"):
        time.sleep(0.05)
    disks = []
    for n in ("root", "request", "source", "output"):
        with open(f"{d}/{n}.raw", "wb") as f:
            f.truncate(64 << 20)
        disks += ["-drive", f"if=none,id={n},file={d}/{n}.raw,format=raw", "-device",
                  f"nvme,serial={n},drive={n}" + (",bootindex=0" if n == "root" else "")]
    args = [QEMU, "-no-user-config", "-nodefaults", "-display", "none", "-no-reboot",
            "-monitor", f"unix:{d}/mon,server,nowait", "-serial", f"file:{d}/serial",
            "-machine", f"q35,smm=on,accel={ACCEL}", "-cpu", CPU + cpu,
            "-global", "driver=cfi.pflash01,property=secure,value=on", "-smp", smp, "-m", "3328M",
            "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={CODE}",
            "-drive", f"if=pflash,format=raw,unit=1,file={d}/vars.fd",
            "-nic", "none", *disks, *extra]
    if chip:
        args += ["-chardev", f"socket,id=tpm,path={d}/sock", "-tpmdev", "emulator,id=tpm0,chardev=tpm",
                 "-device", f"{chip},tpmdev=tpm0"]
    start = time.monotonic()
    vm = subprocess.Popen(args)

    def said():
        try:
            with open(f"{d}/serial", "rb") as f:
                return f.read().decode(errors="replace")
        except FileNotFoundError:
            return ""

    # what the TPM was asked so far: whether a slow boot goes on or goes round
    def commands():
        try:
            with open(f"{d}/tpm.log", "rb") as f:
                return f.read().count(b"SWTPM_IO_Read")
        except FileNotFoundError:
            return 0

    halfway = None
    while vm.poll() is None and time.monotonic() - start < wait and "BdsDxe" not in said():
        time.sleep(0.5)
        if halfway is None and time.monotonic() - start > wait / 3:
            halfway = commands()
    took = time.monotonic() - start
    ok = "BdsDxe" in said()
    cpu_time = sum(os.times()[2:4])
    state = "BOOT MANAGER" if ok else "HUNG" if vm.poll() is None else f"EXITED {vm.returncode}"
    print(f"RESULT {name}: {state} after {took:.0f} s, TPM commands {halfway} at a third, {commands()} in all", flush=True)
    if not ok:
        print("serial:", repr(said()[-1500:]))
        if vm.poll() is None:
            for c in ("info status", "info registers", "info pci"):
                print(monitor(f"{d}/mon", c)[:3000])
            # where it is, more than once
            for _ in range(5):
                time.sleep(2)
                now = monitor(f"{d}/mon", "info registers")
                print("sample:", *[w for w in now.split() if w.startswith(("RIP=", "RCX=", "RDX="))])
            monitor(f"{d}/mon", f"screendump {d}/screen.ppm")
            if os.path.exists(f"{d}/screen.ppm"):
                with open(f"{d}/screen.ppm", "rb") as f:
                    data = f.read()
                print("screen:", len(data), "bytes,", len(set(data[20:])), "values")
    vm.kill()
    vm.wait()
    tpm.kill()
    tpm.wait()
    print(f"cpu time of children so far {sum(os.times()[2:4]) - cpu_time:.0f} s more", flush=True)
    shutil.rmtree(d)


with open("/proc/cpuinfo") as f:
    for line in f:
        if line.startswith(("model name", "address sizes")):
            print(line.strip())
        if not line.strip():
            break
for name, kwargs in [
    ("as the job", {}),
    ("no TPM", dict(chip=None)),
    ("TPM by TIS", dict(chip="tpm-tis")),
]:
    for i in range(6):
        boot(f"{name} #{i + 1}", **kwargs)
