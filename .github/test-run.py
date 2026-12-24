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
import subprocess  # noqa: E402
import tempfile  # noqa: E402
import time  # noqa: E402

JOBS = int(os.environ.get("TEST_RUN_JOBS", "4"))
# the longest first, so none of them starts last and holds up the end
FIRST = ["commonty-storage-net/net", "crash", "powercut_commits", "powercut", "scheduling", "lfs", "handover"]


# binaries whose own tests take turns (net: its scenarios share this process's
# admission limits, so they hold one lock), run as that many processes, each
# with its part of the tests
SPLIT = {"commonty-storage-net/net": 4}


def split(run):
    """The run as SPLIT says, every one of its tests in exactly one part. Kept
    whole when it is given more than --skip's: a part names its tests exactly"""
    parts, args = SPLIT.get(name(run), 1), run["argv"][1:]
    if parts < 2 or args[::2] != ["--skip"] * (len(args) // 2) or len(args) % 2:
        return [run]
    listed = subprocess.check_output([*run["argv"], "--list", "--format", "terse"], cwd=run["cwd"], env=run["env"], text=True)
    tests = [line[: -len(": test")] for line in listed.splitlines() if line.endswith(": test")]
    # no names would run them all: no empty part
    return [dict(run, argv=[run["argv"][0], "--exact", *tests[i::parts]], part=f" {i + 1}/{parts}")
            for i in range(min(parts, len(tests)))] or [run]


def name(run):
    """package/binary, without cargo's hash"""
    stem = os.path.basename(run["argv"][0]).rsplit("-", 1)[0]
    return f"{run['env'].get('CARGO_PKG_NAME', '?')}/{stem}"


def record(to, argv):
    if "rustdoctest" in argv[0]:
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


def one(run):
    start = time.monotonic()
    r = subprocess.run(run["argv"], cwd=run["cwd"], env=run["env"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    return run, r.returncode, r.stdout, time.monotonic() - start


def show(done):
    run, code, out, secs = done
    print(f"     Running {name(run)}{run.get('part', '')} ({secs:.1f} s)", flush=True)
    sys.stdout.buffer.write(out)
    sys.stdout.buffer.flush()
    return None if code == 0 else f"{name(run)}{run.get('part', '')} (exit {code})"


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
    for r in runs:
        r["env"].pop(runner, None)
    start = time.monotonic()
    failed = run_all([part for r in runs for part in split(r)])
    print(f"test-run: {len(runs)} test binaries, {JOBS} at a time, {time.monotonic() - start:.0f} s")
    for f in failed:
        print(f"test-run: FAILED {f}")
    sys.exit(code or (1 if failed else 0))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--record"]:
        record(sys.argv[2], sys.argv[3:])
    else:
        main(sys.argv[1:])
