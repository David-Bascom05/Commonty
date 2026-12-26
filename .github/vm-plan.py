#!/usr/bin/env python3
# One VM test's job (docs/design/ci.md, VM tests): it evaluates its test,
# builds what nixpkgs' cache and main's (kept.py) do not have, and runs it.
#   vm-plan.py make <check> [<same>...]  build the test into $RUNNER_TEMP/test.json,
#                          unless its machines are as at a commit of <same>
#   vm-plan.py run [<part>]              run it, or the one part (`passthru.parts`)
# Tests: .github/tests/test_vm_plan.py
import json
import os
import subprocess
import sys
import time


def sh(*args, **more):
    return subprocess.run(args, check=True, stdout=subprocess.PIPE, text=True, **more).stdout


def flake(root=None, sha=None):
    """The commit alone, not the checkout: the same source in a shallow clone and a whole one"""
    root = root or sh("git", "rev-parse", "--show-toplevel").strip()
    return f"git+file://{root}?shallow=1&rev={sha or sh('git', '-C', root, 'rev-parse', 'HEAD').strip()}"


def evaluated(ref, check):
    # a check with no driver (an Android emulator's) is run by building it
    ask = "c: if !(c ? driver) then { test = c.drvPath; driver = null; } else { test = c.drvPath; drv = c.driver.drvPath; driver = c.driver.outPath; container = c.config.containers != { }; }"
    return json.loads(sh("nix", "eval", "--json", "--no-write-lock-file", f"{ref}#checks.x86_64-linux.{check}", "--apply", ask))


def before(check, base):
    """The test's driver at an earlier commit, None when that does not evaluate"""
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


def make(check, same):
    at = time.time()
    t = evaluated(flake(), check)
    print(f"{check} evaluated in {time.time() - at:.0f} s", flush=True)
    if t["driver"] is None:
        # all it is built from; the check itself is `run`'s
        shown = json.loads(sh("nix", "derivation", "show", t["test"]))
        (drv,) = shown.get("derivations", shown).values()
        needs = drv["inputs"]["drvs"] if "inputs" in drv else drv["inputDrvs"]
        subprocess.run(["nix", "build", "-L", "--no-link", *(f"/nix/store/{os.path.basename(d)}^{','.join(o['outputs'])}" for d, o in needs.items())], check=True)
        keep(t)
        return
    if not only_runs_its_driver(t["test"], t["driver"]):
        raise SystemExit(f"::error::{check}: the derivation does more than run its driver")
    if any(before(check, c) == t["driver"] for c in same):
        print("its machines are the same: nothing to run")
        return
    at = time.time()
    kept = f"{os.environ['RUNNER_TEMP']}/kept"
    more = ["--option", "extra-substituters", f"file://{kept}?trusted=true"] if os.path.isdir(kept) else []
    subprocess.run(["nix", "build", "-L", "--no-link", *more, f"{t['drv']}^*"], check=True)
    print(f"{check} built in {time.time() - at:.0f} s", flush=True)
    keep(t)


def keep(t):
    with open(f"{os.environ['RUNNER_TEMP']}/test.json", "w") as f:
        json.dump(t, f)
    with open(os.environ["GITHUB_OUTPUT"], "a") as f:
        f.write("run=true\n")


def run(part=""):
    if "GH_TOKEN" in os.environ or sh("nix", "config", "show", "access-tokens").strip():
        raise SystemExit("::error::the test would see the job's token")
    here = os.environ["RUNNER_TEMP"]
    with open(f"{here}/test.json") as f:
        t = json.load(f)
    if t["driver"] is None:
        # Nix's sandbox gives it KVM and no network
        return os.execvp("nix", ["nix", "build", "-L", "--no-link", f"{t['test']}^*"])
    for d in ("run", "out"):
        os.makedirs(f"{here}/{d}", exist_ok=True)
    env = [f"PART={part}", f"out={here}/out",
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
    if sys.argv[1] == "make":
        make(sys.argv[2], sys.argv[3:])
    else:
        run(*sys.argv[2:])
