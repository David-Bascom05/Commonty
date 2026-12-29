#!/usr/bin/env python3
# The VM tests of a run (docs/design/ci.md, VM tests). One job looks up which
# have to run and shares them among a few machines; each machine builds what
# its tests need and nixpkgs' cache and main's (kept.py) have not, once, and
# runs them one after another.
#   vm-plan.py share <tests>  of changes.py's, those whose machines have not
#                             passed, as vm.yml's matrix
#   vm-plan.py make <tests>   build a machine's, each into $RUNNER_TEMP/tests
#   vm-plan.py run <number>   run one of them
# Tests: .github/tests/test_vm_plan.py
import functools
import json
import os
import re
import shutil
import subprocess
import sys
import threading
import time

# last, so that .github/queue.py hides no module of Python's (python3 -P)
sys.path.append(os.path.dirname(os.path.abspath(__file__)))
import changes  # noqa: E402

# how many machines a run may take, how many tests vm.yml has steps for on one,
# and the seconds a run is to end in, if it can
MACHINES, SLOTS, SOON = 12, 8, 25 * 60
# by measure on GitHub's machines: a build of a test's own, an evaluation, and
# how much of what a second test builds the first one of other tests did not
BUILD, EVALUATION, APART = 1.45, 40, 0.35


def sh(*args, **more):
    return subprocess.run(args, check=True, stdout=subprocess.PIPE, text=True, **more).stdout


def flake(root=None, sha=None):
    """The commit alone, not the checkout: the same source in a shallow clone and a whole one"""
    root = root or sh("git", "rev-parse", "--show-toplevel").strip()
    return f"git+file://{root}?shallow=1&rev={sha or sh('git', '-C', root, 'rev-parse', 'HEAD').strip()}"


def evaluated(ref, check):
    # a check with no driver (an Android emulator's) is run by building it
    ask = "c: if c ? driver then { test = c.drvPath; drv = c.driver.drvPath; driver = c.driver.outPath; container = c.config.containers != { }; } else { test = c.drvPath; drv = c.drvPath; driver = c.outPath; whole = true; }"
    return json.loads(sh("nix", "eval", "--json", "--no-write-lock-file", f"{ref}#checks.x86_64-linux.{check}", "--apply", ask))


def before(check, base):
    """The test's driver at an earlier commit, None when that does not evaluate"""
    try:
        return evaluated(flake(sha=base), check)["driver"]
    except subprocess.CalledProcessError:
        return None


def only_runs_its_driver(test, driver):
    """Whether the test's derivation does nothing but what `run` does"""
    shown = json.loads(sh("nix", "derivation", "show", test))
    (drv,) = shown.get("derivations", shown).values()
    lines = [line.strip() for line in drv["env"]["buildCommand"].replace("\\\n", " ").splitlines()]
    return [" ".join(line.split()) for line in lines if line and not line.startswith("#")] == [
        "mkdir -p $out", "export LOGFILE=/dev/null", f"{driver}/bin/nixos-test-driver -o $out"]


def side_by_side(jobs, do):
    """do(job) for each, as many at a time as the memory holds: name -> what it gave"""
    free, out, wrong, turn = [memory()], {}, [], threading.Condition()

    def one(name, needs):
        try:
            out[name] = do(name)
        except Exception as e:
            wrong.append((name, e))
        with turn:
            free[0] += needs
            turn.notify_all()

    threads = []
    for name, needs in sorted(jobs.items(), key=lambda j: -j[1]):
        needs = min(needs, memory())
        with turn:
            turn.wait_for(lambda: free[0] >= needs)
            free[0] -= needs
        threads.append(threading.Thread(target=one, args=(name, needs)))
        threads[-1].start()
    for t in threads:
        t.join()
    if wrong:
        raise SystemExit("\n".join(f"::error::{n}: {e}" for n, e in wrong))
    return out


def memory():
    """GB for evaluations: the machine's, less what the rest of it uses"""
    return os.sysconf("SC_PAGE_SIZE") * os.sysconf("SC_PHYS_PAGES") / 1e9 - 2


def size(folder):
    """GB an evaluation takes: an update's test holds several boxes, each twice"""
    return 8 if folder == "updates" else 3.5


def read_alone(root, to):
    """The tree without what no VM test is made from: a test that reads some of
    it after all does not evaluate here, so none passes unseen over a change to it"""
    files = sh("git", "-C", root, "ls-files", "-z").split("\0")[:-1]
    out = {*changes.unread(files)}
    for f in files:
        if f not in out:
            os.makedirs(os.path.dirname(f"{to}/{f}"), exist_ok=True)
            shutil.copy2(f"{root}/{f}", f"{to}/{f}", follow_symlinks=False)
    return f"path:{to}"


def cost(tests, folders, times):
    """The seconds a machine takes for these: each test, and what they build, most of it once"""
    builds = {}
    for t in tests:
        f = folders[t["check"]]
        builds[f] = max(builds.get(f, 0), times[t["name"]][1] * BUILD)
    most = max(builds.values(), default=0)
    return sum(times[t["name"]][0] + EVALUATION for t in tests) + most + APART * (sum(builds.values()) - most)


def shared(tests, folders, times):
    """The tests on as few machines as end soon, tests of one folder together where that is sooner"""
    # full-image.py asks for the image's test by its job's name
    image = [t for t in tests if t["check"] == changes.IMAGE]
    if image and len(tests) > 1:
        return [image, *shared([t for t in tests if t not in image], folders, times)][:MACHINES + 1]
    known = sorted(times.values())
    # one without a time is taken for a long one
    times = {**{t["name"]: known[-1] if known else [600, 600] for t in tests}, **times}
    alone = {t["name"]: cost([t], folders, times) for t in tests}
    first = sorted(tests, key=lambda t: (-alone[t["name"]], t["name"]))
    for n in range(-(-len(tests) // SLOTS), MACHINES + 1):
        machines = [[] for _ in range(n)]
        for t in first:
            least = min((m for m in machines if len(m) < SLOTS), key=lambda m: cost([*m, t], folders, times))
            least.append(t)
        if max((cost(m, folders, times) for m in machines), default=0) <= max(SOON, *alone.values(), 0):
            break
    return sorted((m for m in machines if m), key=lambda m: -cost(m, folders, times))


def folders_of(asked):
    """Every VM test's folder; a check that is none, asked for by hand, stands alone"""
    return {**{t["check"]: t["check"] for t in asked}, **changes.tests()}


def share(asked):
    folders, at = folders_of(asked), time.time()
    need = {t["check"]: size(folders[t["check"]]) for t in asked}
    here = sh("git", "rev-parse", "--show-toplevel").strip()
    alone = f"{os.environ['RUNNER_TEMP']}/read"
    alone, vm_tests = read_alone(here, alone), changes.tests()
    now = side_by_side(need, lambda check: evaluated(alone if check in vm_tests else flake(), check))
    print(f"{len(need)} evaluated in {time.time() - at:.0f} s", flush=True)
    left = [t for t in asked if machines_of(now[t["check"]]) not in t["passed"]]
    # those that a change has only to leave as they were
    was = {}
    for base in {b for t in left for b in t["same"]}:
        subprocess.run(["git", "fetch", "-q", "--depth=1", "origin", base], check=True)
        some = {t["check"]: need[t["check"]] for t in left if base in t["same"]}
        was.update(side_by_side(some, lambda check: before(check, base)))
    left = [t for t in left if was.get(t["check"]) != now[t["check"]]["driver"]]
    for t in asked:
        print(("runs  " if t in left else "passed"), t["name"], machines_of(now[t["check"]]))
    with open(f"{here}/.github/vm-times.json") as f:
        machines = shared(left, folders, json.load(f))
    out = [{"names": ", ".join(t["name"] for t in m),
            "tests": [{"check": t["check"], "part": t["part"], "step": f"{t['name']} {machines_of(now[t['check']])}"} for t in m]} for m in machines]
    with open(os.environ["GITHUB_OUTPUT"], "a") as f:
        f.write(f"machines={json.dumps(out)}\n")


def machines_of(t):
    """The hash that names a test's driver, which holds its machines and its script"""
    return re.match(r"/nix/store/([a-z0-9]{32})-", t["driver"])[1]


def needed(drv):
    """What a derivation is built from"""
    shown = json.loads(sh("nix", "derivation", "show", drv))
    (d,) = shown.get("derivations", shown).values()
    needs = d["inputs"]["drvs"] if "inputs" in d else d["inputDrvs"]
    return {f"/nix/store/{os.path.basename(n)}^{','.join(sorted(o['outputs']))}" for n, o in needs.items()}


def make(tests):
    at, folders = time.time(), folders_of(tests)
    now = side_by_side({t["check"]: size(folders[t["check"]]) for t in tests}, functools.partial(evaluated, flake()))
    print(f"evaluated in {time.time() - at:.0f} s", flush=True)
    for t in tests:
        got = now[t["check"]]
        if not got.get("whole") and not only_runs_its_driver(got["test"], got["driver"]):
            raise SystemExit(f"::error::{t['check']}: the derivation does more than run its driver")
        if not t["step"].endswith(" " + machines_of(got)):
            raise SystemExit(f"::error::{t['check']}: a file that changes.py (unread) takes for unread changes its machines")
    at, here = time.time(), os.environ["RUNNER_TEMP"]
    more = ["--option", "extra-substituters", f"file://{here}/kept?trusted=true"] if os.path.isdir(f"{here}/kept") else []
    # one that does not build fails at its own step, and the others run
    parts = {p for t in now.values() for p in (needed(t["test"]) if t.get("whole") else [f"{t['drv']}^*"])}
    subprocess.run(["nix", "build", "-L", "--no-link", "--keep-going", *more, *sorted(parts)])
    print(f"built in {time.time() - at:.0f} s", flush=True)
    os.makedirs(f"{here}/tests")
    for n, t in enumerate(tests):
        with open(f"{here}/tests/{n}.json", "w") as f:
            json.dump({**now[t["check"]], "check": t["check"], "part": t["part"]}, f)


def clear(here):
    """What the test before left: its folders, and a container's pool, which the
    host's kernel holds (tests/ci/zfs-spool.nix)"""
    subprocess.run(["sudo", "rm", "-rf", f"{here}/run", f"{here}/out"], check=True)
    if os.path.isdir("/proc/spl/kstat/zfs/tank"):
        subprocess.run(["sudo", "zpool", "destroy", "-f", "tank"], check=True)
    subprocess.run(["sudo", "rm", "-rf", "/var/lib/commonty-test-zfs"], check=True)


def run(number):
    if "GH_TOKEN" in os.environ or sh("nix", "config", "show", "access-tokens").strip():
        raise SystemExit("::error::the test would see the job's token")
    here = os.environ["RUNNER_TEMP"]
    with open(f"{here}/tests/{number}.json") as f:
        t = json.load(f)
    if t.get("whole"):
        # Nix's sandbox gives it KVM and no network
        return os.execvp("nix", ["nix", "build", "-L", "--no-link", f"{t['test']}^*"])
    if not os.path.exists(t["driver"]):
        raise SystemExit(f"::error::{t['check']} did not build: the step before says why")
    clear(here)
    for d in ("run", "out"):
        os.makedirs(f"{here}/{d}", exist_ok=True)
    env = [f"PART={t['part']}", f"out={here}/out",
           # the machines' state lies there, a small tmpfs unless set
           "LOGFILE=/dev/null", f"TMPDIR={here}", f"XDG_RUNTIME_DIR={here}"]
    driver = [f"{t['driver']}/bin/nixos-test-driver", "-o", f"{here}/out"]
    if t["container"]:
        # a box that is a container (tests/lib/box-container.nix), on this machine's ZFS
        subprocess.run(["sudo", "modprobe", "zfs"], check=True)
        subprocess.run(["sudo", "mkdir", "-p", "/var/lib/commonty-test-zfs"], check=True)
        subprocess.run(["bash", ".github/apt-install.sh", "systemd-container", "zfsutils-linux"], check=True)
        driver = ["systemd-run", "--scope", "--quiet", "-p", "Delegate=yes", *driver]
    else:
        # no network but the machines' own, as in Nix's sandbox
        driver = ["unshare", "--net", "sh", "-c", 'ip link set lo up && exec "$@"', "sh", *driver]
    os.chdir(f"{here}/run")
    os.execvp("sudo", ["sudo", "env", *env, *driver])


if __name__ == "__main__":
    {"share": share, "make": make}[sys.argv[1]](json.loads(sys.argv[2])) if sys.argv[1] != "run" else run(sys.argv[2])
