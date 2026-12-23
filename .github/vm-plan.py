#!/usr/bin/env python3
# Whether a VM test of a change is the one main's head has (docs/design/ci.md,
# VM tests: what did not change). A test is its derivation: the same .drv has
# the same inputs. Each test's own job (actions/vm-test) asks, and runs the
# test on any doubt. Nothing is stored.
#   vm-plan.py flake                  the flake reference of every eval and build
#   vm-plan.py drv <check> <commit>   the check's drv at that commit, empty when it has none
#   vm-plan.py named <drv> <driver>   fails unless the drv runs that driver
# No token is needed: the evaluated code is a change's own.
import json
import os
import subprocess
import sys

class Refused(Exception):
    pass


def run(*args, env=None):
    r = subprocess.run(args, capture_output=True, text=True, env=env, timeout=900)
    if r.returncode:
        raise Refused(f"{' '.join(args[:4])}: {r.stderr.strip()[-2000:]}")
    return r.stdout


def git(*args):
    return run("git", *args).strip()


def flake(root=None, sha=None):
    """The one flake reference: the commit alone, read the same from a shallow
    clone or a whole one (no revCount either way), so the eval job, the test
    job and the nightly see the same source and name the same drv"""
    root = root or git("rev-parse", "--show-toplevel")
    sha = sha or git("-C", root, "rev-parse", "HEAD")
    return f"git+file://{root}?shallow=1&rev={sha}"


def named(drv, driver):
    """A box container's test runs outside the sandbox (vm-test): this says
    the derivation does nothing but run that very driver, so the same drv is
    the same run. Anything else in its builder is something the job would not do"""
    shown = json.loads(run("nix", "derivation", "show", f"{drv}^*"))
    (d,) = shown.get("derivations", shown).values()
    lines = d["env"]["buildCommand"].replace("\\\n", " ").splitlines()
    got = [" ".join(line.split()) for line in lines if line.strip() and not line.strip().startswith("#")]
    return got == ["mkdir -p $out", "export LOGFILE=/dev/null", f"{driver}/bin/nixos-test-driver -o $out"]


def drv(check, commit):
    ref = f"{flake(sha=commit)}#checks.x86_64-linux"
    # the evaluated code is a change's own: no token in its environment
    env = {k: v for k, v in os.environ.items() if k not in ("GH_TOKEN", "GITHUB_TOKEN")}
    name = json.dumps(check)
    return run("nix", "eval", "--raw", "--no-write-lock-file", ref, "--apply",
               f'cs: if cs ? ${{{name}}} then cs.${{{name}}}.drvPath else ""', env=env).strip()


def main():
    cmd, args = sys.argv[1], sys.argv[2:]
    if cmd == "flake":
        print(flake())
    elif cmd == "drv":
        print(drv(args[0], args[1]))
    elif cmd == "named":
        if not named(args[0], args[1]):
            raise Refused(f"{args[0]} does more than run {args[1]}: this job's run would not be the test")
    else:
        raise SystemExit(f"vm-plan.py: no command {cmd}")


if __name__ == "__main__":
    try:
        main()
    except Refused as e:
        sys.exit(f"::error::{e}")
