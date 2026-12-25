# where the time goes as rounds go by: each machine's processor time, and on
# it the storage service's, the relay's and the devices'
def busy():
    out = {}
    for name, m in {**named, "cloud": cloud, "laptop": laptop}.items():
        f = m.succeed("head -1 /proc/stat").split()
        out[name] = sum(int(f[i]) for i in (1, 2, 3, 6, 7)) / 100
        if name in named:
            out[f"{name} storage"] = int(m.succeed("grep usage_usec /sys/fs/cgroup/commonty.slice/commonty-storage.slice/cpu.stat").split()[1]) / 1e6
    out["cloud worker"] = int(cloud.succeed("grep usage_usec /sys/fs/cgroup/system.slice/storage-worker.service/cpu.stat").split()[1]) / 1e6
    return out


for i in range(1, 7):
    had, at = busy(), time.time()
    took, bad = load(f"round-{i}", 60)
    now, for_ = busy(), time.time() - at
    assert not bad, bad
    files = {n: len(pieces(n)) for n in named}
    print(f"SENDS round {i} repair {nix['repair']}: " + "; ".join(f"{op} {t[len(t) // 2]:.1f}" for op, t in took.items()) + f"; pieces {files}")
    print(f"SENDS processors {i}, seconds of {for_:.0f}: " + "; ".join(f"{k} {now[k] - had[k]:.1f}" for k in now))
for name, m in named.items():
    print("SENDS", name, m.execute("journalctl -u commonty-storage -o cat --no-pager | grep -c 'repair'")[1].strip(), "lines of repair")
    print(m.execute("journalctl -u commonty-storage -o cat --no-pager | grep repair | tail -3")[1])
