"""The storage simulator's speed against main's, on this very machine: both
are built, then run in turns, and the best of each is compared. A slow or
busy machine is slow for both, so it never fails by itself.

python3 .github/storage/speed.py [the commit to compare with; default main]
"""
import os
import re
import subprocess
import sys
import tempfile

ROUNDS = 5
# this tree may be this much slower than main before it counts: two runs of
# one build differ by up to a fifth
SLOWER = 0.25
TEST = "core/storage/sim/tests/speed.rs"
BUILD = ["cargo", "test", "--release", "--locked", "-p", "commonty-storage-sim", "--test", "speed"]


def out(*cmd, cwd=None, env=None):
    return subprocess.run(cmd, cwd=cwd, env=env, check=True, text=True, stdout=subprocess.PIPE).stdout.strip()


def rate(text):
    """Operations a second, from what the test prints"""
    found = re.search(r"([\d.]+) operations/s", text)
    if not found:
        raise SystemExit(f"no speed in what the test printed:\n{text}")
    return float(found[1])


def verdict(main, here):
    """Whether this tree is fast enough, and the line that says so"""
    main, here = max(main), max(here)
    line = f"{here:,.0f} operations a second here, {main:,.0f} on main: {here / main:.0%}"
    return here >= main * (1 - SLOWER), line


def base(wanted):
    if wanted:
        return out("git", "rev-parse", wanted)
    subprocess.run(["git", "fetch", "-q", "--depth=2", "origin", "main"], check=True)
    main = out("git", "rev-parse", "FETCH_HEAD")
    # on main itself: the commit before
    return out("git", "rev-parse", main + "^") if main == out("git", "rev-parse", "HEAD") else main


def main(wanted=None):
    commit = base(wanted)
    if subprocess.run(["git", "cat-file", "-e", f"{commit}:{TEST}"], stderr=subprocess.DEVNULL).returncode:
        print(f"{commit[:9]} has no simulator: nothing to compare with")
        return 0
    with tempfile.TemporaryDirectory() as tmp:
        tree = os.path.join(tmp, "main")
        subprocess.run(["git", "worktree", "add", "-q", "--detach", tree, commit], check=True)
        try:
            # one directory of builds each, or each would rebuild the other's
            there = {**os.environ, "CARGO_TARGET_DIR": os.path.join(tmp, "target")}
            both = {"main": (tree, there), "here": (None, None)}
            for cwd, env in both.values():
                subprocess.run([*BUILD, "--no-run"], cwd=cwd, env=env, check=True)
            rates = {"main": [], "here": []}
            for _ in range(ROUNDS):
                for name, (cwd, env) in both.items():
                    rates[name].append(rate(out(*BUILD, "--", "--nocapture", "--include-ignored", cwd=cwd, env=env)))
        finally:
            subprocess.run(["git", "worktree", "remove", "--force", tree], check=True)
    good, line = verdict(rates["main"], rates["here"])
    print(line)
    return 0 if good else 1


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
