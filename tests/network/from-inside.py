# Connects to unix sockets as a running unit would, with its own view of the
# files, its user and its groups: one line per socket, "in" or why not.
#   from-inside.py <unit> <socket>...
import ctypes, errno, os, socket, subprocess, sys

unit, *sockets = sys.argv[1:]
pid = subprocess.run(["systemctl", "show", "-P", "MainPID", unit], check=True, capture_output=True, text=True).stdout.strip()
assert pid != "0", f"{unit} does not run"
is_ = dict(l.split(":", 1) for l in open(f"/proc/{pid}/status").read().splitlines())
libc = ctypes.CDLL(None, use_errno=True)
view = os.open(f"/proc/{pid}/ns/mnt", os.O_RDONLY)
assert libc.setns(view, 0) == 0, os.strerror(ctypes.get_errno())
os.setgroups([int(g) for g in is_["Groups"].split()])
os.setgid(int(is_["Gid"].split()[1]))
os.setuid(int(is_["Uid"].split()[1]))
for s in sockets:
    try:
        socket.socket(socket.AF_UNIX).connect(s)
        print("in")
    except OSError as e:
        print(errno.errorcode[e.errno])
