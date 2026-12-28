#!/usr/bin/env python3
# By hand: as root: runs vim, htop and tmux
# Records what real programs print, for tests/web/terminal.test.mjs: each one
# run in an 80 by 24 terminal with nothing of this computer around it, its
# keys typed, its bytes kept as they came (<name>.bytes), and the screen tmux
# makes of them (<name>.screen). As root, on Linux:
#   python3 tests/web/terminal/record.py [name...]
import fcntl
import os
import pty
import select
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ENV = {"TERM": "xterm-256color", "LANG": "C.UTF-8", "PATH": "/usr/bin:/bin", "PS1": "ann@garden:~$ ", "USER": "ann", "SHELL": "/bin/sh"}
TEXT = "".join(f"{i:3} \tthe quick brown fox, 中文 and e\u0301, jumps over line {i} {'and on ' * (i % 13)}\n" for i in range(1, 120))
SHELL = ["bash", "--norc", "--noprofile"]
RUNS = {
    "shell": (SHELL, ["ls --color=always -a /home/ann\r", "echo helllo", "\x1b[D\x1b[D\x7f\r", "printf '\\e[1;31mred\\e[0m \\e[7mturned\\e[0m 中文\\n'\r",
                      "seq 1 40\r", "wrongg", "\x01right \x05\x17", "\x12seq", "\x07", "clear\r", "echo a long line that is typed past the edge of the screen and goes on with the next one, back\x1b[H"]),
    "vim": (["vim", "-u", "NONE", "-c", "set nocp nu hls ruler showcmd", "text"], ["/line 3\r", "nn", "dd", "Oa new 中 line\x1b", "\x06\x06", "\x15", ":vsplit\r", "10j", ":set list\r", "ihalf"]),
    "vim-left": (SHELL, ["echo before\r", "vim -u NONE -c 'set nocp' text\r", "\x06", ":q!\r", "echo after\r"]),
    "less": (["less", "-R", "text"], [" ", " ", "/fox\r", "n", "k", "k", "b", "j"]),
    "htop": (["htop", "-d", "100"], ["\x1b[B", "\x1b[B", "t"]),
    "tmux": (["tmux", "-L", "recorded", "-f", "/dev/null", "new-session", " ".join(SHELL)], ["cat text\r", "\x02%", "seq 1 30\r", "\x02\"", "echo 中文\r", "\x02o", "ls\r"]),
}


def played(command, keys, home):
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(home)
        # processes, a name and mounts of its own
        run = ["unshare", "--pid", "--fork", "--mount-proc", "--uts", "--kill-child", "sh", "-c", 'hostname garden; exec "$@"', "sh", *command]
        os.execvpe(run[0], run, {**ENV, "HOME": home, "TMUX_TMPDIR": home})
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
    out = b""

    def until_quiet(quiet=0.4, most=3):
        nonlocal out
        end = time.time() + most
        while time.time() < end and select.select([fd], [], [], quiet)[0]:
            try:
                out += os.read(fd, 65536)
            except OSError:
                return

    until_quiet(1)
    for k in keys:
        os.write(fd, k.encode())
        until_quiet()
    os.kill(pid, signal.SIGKILL)
    os.waitpid(pid, 0)
    return out


def shown(path):
    with tempfile.TemporaryDirectory() as d:
        conf = os.path.join(d, "conf")
        with open(conf, "w") as f:
            f.write("set -g status off\nset -g default-terminal tmux-256color\n")
        tmux = ["tmux", "-u", "-S", os.path.join(d, "s"), "-f", conf]
        env = {**ENV, "HOME": d}
        subprocess.run([*tmux, "new-session", "-d", "-x", "80", "-y", "24", f"stty raw -echo; cat '{path}'; sleep 60"], check=True, env=env)
        time.sleep(1)
        got = subprocess.run([*tmux, "capture-pane", "-p"], check=True, env=env, capture_output=True).stdout.decode()
        subprocess.run([*tmux, "kill-server"], check=True, env=env)
        return "\n".join(l.rstrip() for l in got.split("\n"))


for name in sys.argv[1:] or RUNS:
    command, keys = RUNS[name]
    home = "/home/ann"
    os.makedirs(home, exist_ok=False)
    try:
        with open(f"{home}/text", "w") as f:
            f.write(TEXT)
        out = played(command, keys, home)
    finally:
        subprocess.run(["rm", "-rf", home], check=True)
    path = os.path.join(HERE, name + ".bytes")
    with open(path, "wb") as f:
        f.write(out)
    with open(os.path.join(HERE, name + ".screen"), "w") as f:
        f.write(shown(path))
    print(name, len(out))
