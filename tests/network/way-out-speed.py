# How fast our network code carries a device's whole traffic through a box,
# and what a home's upload leaves for the box's other work: a device, a home
# with its box, and a site, in network namespaces. Measures, checks nothing;
# touches no real network. As root, with iperf3 and ping, on cgroup v1 or v2:
#   python3 tests/network/way-out-speed.py <commonty-privnet, built for release>
import json, os, subprocess, sys, time

PRIVNET = os.path.abspath(sys.argv[1])
HOW = os.environ.get("HOW", "kernel stack out").split()
SECONDS = int(os.environ.get("SECONDS_EACH", "8"))
run = lambda *a: subprocess.run(a, check=True, capture_output=True, text=True).stdout
N = ["w-device", "w-home", "w-box", "w-site"]
inside = lambda n, *a: ["ip", "netns", "exec", f"w-{n}", *a]
going, lines = [], []

def cpu(cores):
    """The box's program gets this many cores' time, whatever it asks for"""
    q = int(cores * 100000)
    if os.path.exists("/sys/fs/cgroup/cpu/cpu.cfs_quota_us"):
        g = "/sys/fs/cgroup/cpu/commonty-way"
        os.makedirs(g, exist_ok=True)
        open(f"{g}/cpu.cfs_quota_us", "w").write(str(q))
    else:
        g = "/sys/fs/cgroup/commonty-way"
        os.makedirs(g, exist_ok=True)
        open(f"{g}/cpu.max", "w").write(f"{q} 100000")
    return g

def used(pid):
    f = open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split()
    return (int(f[11]) + int(f[12])) / os.sysconf("SC_CLK_TCK")

def world():
    for n in N:
        run("ip", "netns", "add", n)
        run("ip", "-n", n, "link", "set", "lo", "up")
    # the home's router joins the three
    for i, n in enumerate(["device", "box", "site"], 1):
        run("ip", "link", "add", f"to-{n}", "netns", "w-home", "type", "veth", "peer", "name", "eth0", "netns", f"w-{n}")
        for ns, dev, a in [("w-home", f"to-{n}", f"10.9.{i}.1"), (f"w-{n}", "eth0", f"10.9.{i}.2")]:
            run("ip", "-n", ns, "addr", "add", f"{a}/24", "dev", dev)
            run("ip", "-n", ns, "link", "set", dev, "up")
        run("ip", "-n", f"w-{n}", "route", "add", "default", "via", f"10.9.{i}.1")
    run(*inside("home", "sysctl", "-qw", "net.ipv4.ip_forward=1"))

def upload(mbit, ms):
    """What leaves the box goes at the home's upload, with a way of `ms`"""
    subprocess.run(["tc", "-n", "w-box", "qdisc", "del", "dev", "eth0", "root"], capture_output=True)
    if ms:
        # by a program, as not every kernel has netem
        line = subprocess.Popen([PRIVNET, "way", "far", str(ms), "w-device", "far0", "w-home", "far0"], stdout=subprocess.PIPE, text=True)
        lines.append(line); line.stdout.readline()
        for ns, a in [("w-device", "10.9.4.2"), ("w-home", "10.9.4.1")]:
            run("ip", "-n", ns, "addr", "add", f"{a}/24", "dev", "far0")
            run("ip", "-n", ns, "link", "set", "far0", "up")
        # and by no other, which our transport would find
        run("ip", "-n", "w-device", "link", "set", "eth0", "down")
        run("ip", "-n", "w-device", "route", "replace", "default", "via", "10.9.4.1")
    if mbit:
        # a home router's plain queue: 100 ms of it
        run("tc", "-n", "w-box", "qdisc", "add", "dev", "eth0", "root", "tbf", "rate", f"{mbit}mbit", "burst", "20kb", "latency", "100ms")

def start(ns, *a, group=None):
    p = subprocess.Popen(inside(ns, PRIVNET, "way", *a), stdout=subprocess.PIPE, stderr=open(os.environ.get("WAY_LOG", "/dev/null"), "a"), text=True)
    going.append(p)
    if group:
        open(f"{group}/cgroup.procs", "w").write(str(p.pid))
    return p, p.stdout.readline().strip()

def iperf(ns, to, *a, port=5201, seconds=SECONDS):
    return subprocess.Popen(inside(ns, "iperf3", "-J", "-c", to, "-p", str(port), "-t", str(seconds), "-O", "1", *a), stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)

def rate(p):
    r = json.loads(p.communicate()[0])
    if "error" in r: return r["error"]
    e = r["end"]
    return round((e.get("sum_received") or e["sum"])["bits_per_second"] / 1e6, 1)

def ping(ns, to, n=20):
    o = subprocess.run(inside(ns, "ping", "-q", "-i", "0.2", "-c", str(n), to), capture_output=True, text=True).stdout
    return float(o.rsplit("=", 1)[1].split("/")[1]) if "=" in o else None

def ends():
    for p in going:
        p.kill(); p.wait()
    going.clear()

def pair(how, cores):
    g = cpu(cores)
    box, at = start("box", how, "10.9.2.2:7000", "way0" if how == "kernel" else "10.9.3.2", group=g)
    if how == "kernel":
        for p in ("5201", "5202"):
            going.append(subprocess.Popen(inside("box", "iperf3", "-s", "-p", p), stdout=subprocess.DEVNULL))
    device, _ = start("device", "device", "0.0.0.0:7000", "10.9.2.2:7000", "way0", *(["out"] if how == "out" else []))
    for p in ("5201", "5202"):
        going.append(subprocess.Popen(inside("site", "iperf3", "-s", "-p", p), stdout=subprocess.DEVNULL))
    time.sleep(2)
    return box, device, at

def one(at, box, device, *a):
    b, d, t = used(box.pid), used(device.pid), time.time()
    r = rate(iperf("device", at, *a))
    s = time.time() - t
    return r, round((used(box.pid) - b) / s, 2), round((used(device.pid) - d) / s, 2)

def plain():
    going.append(subprocess.Popen(inside("site", "iperf3", "-s"), stdout=subprocess.DEVNULL)); time.sleep(.5)
    r = [rate(iperf("device", "10.9.3.2", "-R", *a, seconds=4)) for a in ([], ["-P", "8"])]
    ends()
    return r

def say(*a): print(*a, flush=True)

try:
    for n in N: subprocess.run(["ip", "netns", "del", n], capture_output=True)
    world()
    say("the made-up network by itself, Mbit/s:", *plain())
    say("\nMbit/s (the box's program's cores used, the device's)")
    for ms in map(int, os.environ.get("MS", "0 10").split()):
        upload(None, ms)
        if ms: say(f"the made-up network by itself, {ms} ms each way:", *plain())
        for how in HOW:
            for cores in (4, 1, .5):
                box, device, at = pair(how, cores)
                for what, a in [("down, 1 connection", ["-R"]), ("down, 8", ["-R", "-P", "8"]), ("up, 1", [])]:
                    say(f"{ms:>2} ms away | {how:6} | {cores} cores | {what:18} |", *one(at, box, device, *a))
                ends()
    say("\na home's upload of 20 Mbit/s, the device 10 ms away each way")
    upload(20, None)
    for how in HOW:
        box, device, at = pair(how, 1)
        say(f"{how}: the way out by itself:", rate(iperf("device", at, "-R")))
        say(f"{how}: the box's own upload by itself:", rate(iperf("box", "10.9.3.2", port=5202)), "a round trip with nothing going, ms:", ping("box", "10.9.3.2"))
        # the box's own by either way TCP has of finding its speed
        for many, how_tcp in [(1, "cubic"), (8, "cubic"), (1, "bbr"), (8, "bbr")]:
            w = iperf("device", at, "-R", "-P", str(many), seconds=SECONDS + 4)
            time.sleep(2)
            o = iperf("box", "10.9.3.2", "-C", how_tcp, port=5202, seconds=SECONDS)
            ms = ping("box", "10.9.3.2")
            say(f"{how}: both, the way out with {many}: {rate(w)}, the box's own upload by {how_tcp} {rate(o)}, its round trip {ms} ms")
        ends()
finally:
    ends()
    for p in lines: p.kill()
    for n in N: subprocess.run(["ip", "netns", "del", n], capture_output=True)
