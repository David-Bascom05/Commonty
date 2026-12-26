#!/usr/bin/env python3
# `cargo test`, its test binaries several at a time (app.yml; docs/design/ci.md,
# One build a job). Cargo runs them one after another; most of their time is
# waiting, not computing.
#   test-run.py <cargo test's arguments, with its "--" ones>
# Cargo builds and is given this script as the target's runner, which only notes
# each binary with the folder, arguments and environment cargo gave it. They are
# then run JOBS at a time, each one's output in one piece. Doctests run as they
# come. Fails if any did, naming them.
import os
import sys

# .github has a queue.py, which must not stand for Python's own
sys.path = [p for p in sys.path if os.path.abspath(p or ".") != os.path.dirname(os.path.abspath(__file__))]

# now, not at the first use: it imports queue, by whatever the path is then
import concurrent.futures.thread  # noqa: E402
import json  # noqa: E402
import shutil  # noqa: E402
import subprocess  # noqa: E402
import tempfile  # noqa: E402
import time  # noqa: E402

JOBS = int(os.environ.get("TEST_RUN_JOBS", "4"))
# the longest first, so none of them starts last and holds up the end
FIRST = ["commonty-storage-net/net", "crash", "powercut_commits", "powercut", "scheduling", "lfs", "handover",
         "commonty_app_pages", "commonty_app_device"]


def name(run):
    """package/binary, without cargo's hash"""
    stem = os.path.basename(run["argv"][0]).rsplit("-", 1)[0]
    return f"{run['env'].get('CARGO_PKG_NAME', '?')}/{stem}"


def record(to, argv):
    if "rustdoctest" in argv[0]:
        # Windows' execv starts the program and says all went well before it ends
        if os.name == "nt":
            sys.exit(subprocess.call(argv))
        os.execv(argv[0], argv)
    env = dict(os.environ)
    with open(to, "a") as f:
        f.write(json.dumps({"argv": argv, "cwd": os.getcwd(), "env": env}) + "\n")


def rank(run):
    n = name(run)
    for i, first in enumerate(FIRST):
        if n == first or n.split("/", 1)[1] == first:
            return i
    return len(FIRST)


def memory():
    """A folder in memory for the tests' own folders (None: too little of it).
    Every flush to the disk is still asked for, and costs nothing: a test's
    folder does not outlive the test"""
    shm = "/dev/shm"
    if os.path.isdir(shm) and os.access(shm, os.W_OK) and shutil.disk_usage(shm).free >= 4 << 30:
        return shm
    return None


def folder():
    """Where the tests' own folders go, and the variables that say so. A
    Mac's stay where the system puts them: a socket's path has 104 bytes
    there, and its own temporary folder takes half of them"""
    if sys.platform == "win32":
        # the build's drive, not the system's: the tests wait for each flush
        return os.environ.get("RUNNER_TEMP"), ["TMP", "TEMP"]
    return (memory(), ["TMPDIR"]) if sys.platform == "linux" else (None, [])


def one(run):
    start = time.monotonic()
    r = subprocess.run(run["argv"], cwd=run["cwd"], env=run["env"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    return run, r.returncode, r.stdout, time.monotonic() - start


def show(done):
    run, code, out, secs = done
    print(f"     Running {name(run)} ({secs:.1f} s)", flush=True)
    sys.stdout.buffer.write(out)
    sys.stdout.buffer.flush()
    return None if code == 0 else f"{name(run)} (exit {code})"


def run_all(runs, jobs=JOBS):
    """Every run; the names of those that failed"""
    with concurrent.futures.ThreadPoolExecutor(jobs) as pool:
        going = [pool.submit(one, r) for r in sorted(runs, key=rank)]
        failed = [show(f.result()) for f in concurrent.futures.as_completed(going)]
    return [f for f in failed if f]


def main(args):
    with tempfile.TemporaryDirectory() as d:
        listed = os.path.join(d, "runs")
        open(listed, "w").close()
        host = next(l.split()[1] for l in subprocess.check_output(["rustc", "-vV"], text=True).splitlines()
                    if l.startswith("host:"))
        runner = f"CARGO_TARGET_{host.upper().replace('-', '_')}_RUNNER"
        env = dict(os.environ, **{runner: f"{sys.executable} -B {os.path.abspath(__file__)} --record {listed}"})
        code = subprocess.call(["cargo", "test", *args], env=env)
        with open(listed) as f:
            runs = [json.loads(line) for line in f]
    start = time.monotonic()
    where, said = folder()
    with tempfile.TemporaryDirectory(dir=where, ignore_cleanup_errors=True) as tmp:
        # as /tmp: some tests act as another user
        os.chmod(tmp, 0o1777)
        for r in runs:
            r["env"].pop(runner, None)
            r["env"].update(dict.fromkeys(said, tmp))
        failed = run_all(runs)
    print(f"test-run: {len(runs)} test binaries, {JOBS} at a time, {time.monotonic() - start:.0f} s")
    for f in failed:
        print(f"test-run: FAILED {f}")
    sys.exit(code or (1 if failed else 0))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--record"]:
        record(sys.argv[2], sys.argv[3:])
    else:
        main(sys.argv[1:])
