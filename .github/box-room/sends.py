# Why a device's round takes longer as rounds go by: the same two devices for
# five minutes, then nobody but one device, an old one and a new one
def busy():
    out = {}
    for name, m in {**named, "cloud": cloud, "laptop": laptop}.items():
        f = m.succeed("head -1 /proc/stat").split()
        out[name] = sum(int(f[i]) for i in (1, 2, 3, 6, 7)) / 100
        out[f"{name} waits"] = int(m.succeed("head -1 /proc/pressure/cpu").split("total=")[1]) / 1e6
        if name in named:
            out[f"{name} storage"] = int(m.succeed("grep usage_usec /sys/fs/cgroup/commonty.slice/commonty-storage.slice/cpu.stat").split()[1]) / 1e6
            out[f"{name} disk"] = sum((int(x.split()[6]) + int(x.split()[10])) / 1e3 for x in m.succeed("cat /proc/diskstats").splitlines() if x.split()[2] == "vdb")
    out["cloud worker"] = int(cloud.succeed("grep usage_usec /sys/fs/cgroup/system.slice/storage-worker.service/cpu.stat").split()[1]) / 1e6
    return out


def measured(what, start, seconds=None):
    laptop.succeed("systemctl reset-failed 'load*' 2>/dev/null || true", "rm -f /tmp/load-stop /tmp/sends-*")
    had, at = busy(), time.time()
    for i, args in enumerate(start):
        laptop.succeed(f"systemd-run --unit=load{i} --setenv=PATH=$PATH sh -c 'exec python3 /etc/sends-load.py {args} > /tmp/sends-{i}'")
    if seconds:
        time.sleep(seconds)
        laptop.succeed("touch /tmp/load-stop")
    for i in range(len(start)):
        laptop.wait_until_fails(f"systemctl is-active --quiet load{i}", timeout=900)
    now, for_ = busy(), time.time() - at
    for line in sorted(laptop.succeed("cat /tmp/sends-*").splitlines()):
        print("SENDS", nix["repair"], what, line)
    print("SENDS", nix["repair"], what, f"pieces { {n: len(pieces(n)) for n in named} }")
    print("SENDS", nix["repair"], what, f"processor seconds of {for_:.0f}: " + "; ".join(f"{k} {now[k] - had[k]:.1f}" for k in now))


device("/tmp/late-w")
device("/tmp/late-r")
measured("one-first", ["/tmp/writer0 /tmp/reader0 a 4"])
measured("two", ["/tmp/writer0 /tmp/reader0 b 0", "/tmp/writer1 /tmp/reader1 c 0"], 300)
measured("one-after", ["/tmp/writer0 /tmp/reader0 d 4"])
measured("one-new", ["/tmp/late-w /tmp/late-r e 4"])
for name, m in named.items():
    print("SENDS", nix["repair"], name, m.execute("journalctl -u commonty-storage -o cat --no-pager | grep -vE 'allowance|copies|repair' | cut -c1-160 | sort | uniq -c | sort -rn | head -12")[1])
