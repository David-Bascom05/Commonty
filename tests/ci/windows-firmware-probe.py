"""Scratch: does the Windows job's firmware get to its boot manager on this CPU?

The job's machine (core/ci/executor/src/vm.rs, launch_windows) with empty
disks: the firmware says "BdsDxe:" on the serial port once it looks for
something to boot. A guest that hangs before never says it
"""
import glob
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time

QEMU, CODE, VARS, SWTPM, ACCEL, DCODE, DVARS, SYMBOLS, ADDR2LINE = sys.argv[1:10]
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


# the loaded images the debug log names: base, entry, name
def images(log):
    found = []
    for m in re.finditer(r"Loading (?:SMM )?driver at 0x([0-9A-Fa-f]+) EntryPoint=0x([0-9A-Fa-f]+) (\S+?)\.efi", log):
        found.append((int(m[1], 16), int(m[2], 16), m[3]))
    return found


# the function and line at an address: the image loaded last at or below it
def where(address, loaded):
    below = [(base, i, name) for i, (base, _, name) in enumerate(loaded) if 0 <= address - base < 0x200000]
    if not below:
        return None
    base, _, name = max(below, key=lambda b: (b[0], b[1]))
    # two drivers of one name are kept as Name_GUID.debug: say both
    said = []
    for symbols in sorted(glob.glob(f"{SYMBOLS}/{name}.debug") + glob.glob(f"{SYMBOLS}/{name}_*-*.debug")):
        line = subprocess.run([ADDR2LINE, "-f", "-i", "-p", "-e", symbols, hex(address - base)],
                              capture_output=True, text=True).stdout.strip()
        if not line.startswith("??"):
            said.append(line)
    if not said:
        return None
    return f"{name}+{address - base:#x}: {' | or | '.join(said)}"


def report(d, path):
    try:
        with open(path, "rb") as f:
            log = f.read().decode(errors="replace")
    except FileNotFoundError:
        return
    loaded = images(log)
    print(f"{len(loaded)} images loaded; the debug log ends:")
    print("\n".join(log.splitlines()[-40:]))
    # a check of the arithmetic: an entry point must read as one
    for base, entry, name in loaded[-3:]:
        print("check:", where(entry, loaded))
    # the other processors too
    for n, rip in enumerate(re.findall(r"RIP=([0-9a-f]+)", monitor(f"{d}/mon", "info registers -a"))):
        print(f"processor {n} at {int(rip, 16):#x}:", where(int(rip, 16), loaded))
    registers = monitor(f"{d}/mon", "info registers")
    for reg in ("RIP", "RSP"):
        m = re.search(reg + r"=([0-9a-f]+)", registers)
        if not m:
            continue
        value = int(m[1], 16)
        if reg == "RIP":
            print("RIP is in", where(value, loaded))
            code = monitor(f"{d}/mon", f"x/24i {value - 48:#x}")
            print(*[line for line in code.splitlines() if line.startswith("0x")], sep="\n")
        else:
            # every word of the stack that points into an image: the callers
            words = re.findall(r"0x([0-9a-f]{16})", monitor(f"{d}/mon", f"x/192gx {value:#x}"))
            for n, word in enumerate(words):
                at = where(int(word, 16), loaded)
                if at:
                    print(f"stack +{n * 8:#x}: {at}")


def boot(name, cpu="", extra=(), smp="2", wait=90, chip="tpm-crb", code=None, variables=None):
    d = tempfile.mkdtemp()
    debugging = code is not None
    code = code or CODE
    if debugging:
        extra = (*extra, "-chardev", f"file,id=debug,path={d}/debug", "-device", "isa-debugcon,iobase=0x402,chardev=debug")
    shutil.copy(variables or VARS, f"{d}/vars.fd")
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
            "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={code}",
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
            if debugging:
                report(d, f"{d}/debug")
            try:
                with open(f"{d}/tpm.log", errors="replace") as f:
                    print("the TPM's log ends:", "".join(f.readlines()[-40:]), sep="\n")
            except FileNotFoundError:
                pass
    vm.kill()
    vm.wait()
    tpm.kill()
    tpm.wait()
    print(f"cpu time of children so far {sum(os.times()[2:4]) - cpu_time:.0f} s more", flush=True)
    shutil.rmtree(d)
    return ok


with open("/proc/cpuinfo") as f:
    for line in f:
        if line.startswith(("model name", "address sizes")):
            print(line.strip())
        if not line.strip():
            break
# does this CPU hang the job's own firmware at all
hung = sum(not boot(f"as the job #{i + 1}") for i in range(12))
print(f"the job's firmware: {hung} of 12 hung", flush=True)
# the debug build, until three hangs are told or forty boots passed
told = 0
for i in range(40):
    told += not boot(f"debug #{i + 1}", code=DCODE, variables=DVARS)
    if told == 3:
        break
print(f"the debug firmware: {told} of {i + 1} hung")
