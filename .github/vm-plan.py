#!/usr/bin/env python3
# The VM tests, built once for all their jobs (docs/design/ci.md, VM tests).
# One job evaluates and builds every test the run needs and hands on what
# nixpkgs' own cache does not have; a test's job takes its share and runs it,
# and neither evaluates nor builds anything.
#   vm-plan.py build <dir>   build $CHECKS ([{check, base}]) but those that are the
#                            same at `base`, where they passed; <dir> is the run's artifact
#   vm-plan.py run <dir> <check>   run one from it
# Tests: .github/tests/test_vm_plan.py
import collections
import concurrent.futures
import json
import os
import subprocess
import sys
import threading

CACHE = "cache.nixos.org-1:"
# a guest whose kernel is told its processor's clock is this many kHz takes a
# second for each 300 million ticks: ten times as many as there are, on a 3 GHz
# machine. Every wait in it, old releases' included, is that much shorter. The
# hardware clock is read at the start alone: a driver that sets the time from it
# later puts one machine minutes behind the others
FAST = "no-kvmclock tsc=reliable clocksource=tsc tsc_early_khz=300000 initcall_blacklist=cmos_init"
# the releases tests' machines take 6 GB each to evaluate: one at a time
HEAVY = threading.Lock()


def sh(*args, **more):
    return subprocess.run(args, check=True, stdout=subprocess.PIPE, text=True, **more).stdout


def flake(root=None, sha=None):
    """The commit alone, not the checkout: the same source in a shallow clone and a whole one"""
    root = root or sh("git", "rev-parse", "--show-toplevel").strip()
    return f"git+file://{root}?shallow=1&rev={sha or sh('git', '-C', root, 'rev-parse', 'HEAD').strip()}"


def evaluated(ref, check):
    ask = "c: { test = c.drvPath; drv = c.driver.drvPath; driver = c.driver.outPath; container = c.config.containers != { }; }"
    args = ["nix", "eval", "--json", "--no-write-lock-file", f"{ref}#checks.x86_64-linux.{check}", "--apply", ask]
    if check.startswith(("releases-", "rollout")):
        with HEAVY:
            return json.loads(sh(*args))
    return json.loads(sh(*args))


def passed(check, base):
    """The test's driver at the commit where it passed, None when that does not evaluate"""
    try:
        subprocess.run(["git", "fetch", "-q", "--depth=1", "origin", base], check=True)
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


def closure(path):
    """Every path `path` needs -> whether nixpkgs' cache has it"""
    got = json.loads(sh("nix", "path-info", "-r", "--json", path))
    items = got.items() if isinstance(got, dict) else [(p["path"], p) for p in got]
    return {p: any(s.startswith(CACHE) for s in i.get("signatures") or []) for p, i in items}


def groups(ours):
    """{test: its paths} -> [(tests, paths)], each path once, with the tests that
    need it; what a path refers to is needed by at least the same tests, so it
    stands in an earlier group or its own"""
    by = collections.defaultdict(list)
    for path in sorted({p for ps in ours.values() for p in ps}):
        by[tuple(sorted(t for t, ps in ours.items() if path in ps))].append(path)
    return sorted(by.items(), key=lambda g: (-len(g[0]), g[0]))


def chosen(asked):
    """{check: what evaluated() says} of the tests that are not the same where they passed"""
    ref = flake()
    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        now = pool.map(lambda t: evaluated(ref, t["check"]), asked)
        then = pool.map(lambda t: t["base"] and passed(t["check"], t["base"]), asked)
        found = {t["check"]: n for t, n, old in zip(asked, now, then, strict=True) if n["driver"] != old}
    more = [c for c, t in found.items() if not only_runs_its_driver(t["test"], t["driver"])]
    if more:
        raise SystemExit(f"::error::{', '.join(more)}: the derivation does more than run its driver")
    print(f"{len(asked)} tests evaluated, {len(found)} to run: {' '.join(found)}", flush=True)
    with open(os.environ["GITHUB_OUTPUT"], "a") as f:
        f.write(f"vm={json.dumps(list(found))}\n")
    return found


def build(where, asked):
    found = chosen(asked)
    if not found:
        return
    more = os.environ.get("FROM", "")
    subprocess.run(["nix", "build", "-L", "--no-link", "--fallback", *(["--option", "extra-substituters", more] if more else []),
                    *(f"{t['drv']}^*" for t in found.values())], check=True)
    all_of = {c: closure(t["driver"]) for c, t in found.items()}
    os.makedirs(where, exist_ok=True)
    shares = groups({c: [p for p, cached in ps.items() if not cached] for c, ps in all_of.items()})
    for i, (_, paths) in enumerate(shares):
        with open(f"{where}/{i}.zst", "wb") as f:
            out = subprocess.Popen(["nix-store", "--export", *paths], stdout=subprocess.PIPE)
            subprocess.run(["zstd", "-q", "-T0", "-3"], stdin=out.stdout, stdout=f, check=True)
            if out.wait():
                raise SystemExit(f"::error::nix-store --export failed on group {i}")
    for c, t in found.items():
        t["cached"] = sorted(p for p, cached in all_of[c].items() if cached)
        t["shares"] = [i for i, (who, _) in enumerate(shares) if c in who]
        with open(f"{where}/{c}.json", "w") as f:
            json.dump(t, f)
    print(f"{sum(len(p) for _, p in shares)} paths of our own in {len(shares)} files")


def run(where, check):
    with open(f"{where}/{check}.json") as f:
        t = json.load(f)
    # a lookup the cache drops is asked for again, not remembered as a miss
    for left in (2, 1, 0):
        got = subprocess.run(["nix", "copy", "--option", "narinfo-cache-negative-ttl", "0", "--from", "https://cache.nixos.org", "--stdin"],
                             input="\n".join(t["cached"]), text=True, check=not left)
        if not got.returncode:
            break
    for i in t["shares"]:
        subprocess.run(f"zstd -dcq '{where}/{i}.zst' | sudo \"$(command -v nix-store)\" --import > /dev/null", shell=True, check=True)
    here = os.environ["RUNNER_TEMP"]
    for d in ("run", "out"):
        os.makedirs(f"{here}/{d}", exist_ok=True)
    env = [f"QEMU_KERNEL_PARAMS={FAST if os.environ.get('CLOCK') == 'fast' else ''}", f"out={here}/out",
           # the machines' state lies there, a small tmpfs unless set
           "LOGFILE=/dev/null", f"TMPDIR={here}", f"XDG_RUNTIME_DIR={here}"]
    driver = [f"{t['driver']}/bin/nixos-test-driver", "-o", f"{here}/out"]
    if t["container"]:
        # a box that is a container (tests/lib/box-container.nix), on this machine's ZFS
        subprocess.run(["sudo", "modprobe", "zfs"], check=True)
        subprocess.run(["sudo", "mkdir", "-p", "/var/lib/commonty-test-zfs"], check=True)
        subprocess.run(["bash", ".github/apt-install.sh", "systemd-container"], check=True)
        driver = ["systemd-run", "--scope", "--quiet", "-p", "Delegate=yes", *driver]
    else:
        # no network but the machines' own, as in Nix's sandbox
        driver = ["unshare", "--net", "sh", "-c", 'ip link set lo up && exec "$@"', "sh", *driver]
    os.chdir(f"{here}/run")
    os.execvp("sudo", ["sudo", "env", *env, *driver])


if __name__ == "__main__":
    if sys.argv[1] == "build":
        build(os.path.abspath(sys.argv[2]), json.loads(os.environ["CHECKS"]))
    else:
        run(os.path.abspath(sys.argv[2]), sys.argv[3])
