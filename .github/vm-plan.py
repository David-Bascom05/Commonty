#!/usr/bin/env python3
# Which VM tests a run of vm.yml runs (docs/design/ci.md, VM tests: what did
# not change). A test is its derivation: the same .drv has the same inputs.
# The merge queue's run evaluates each test at main's head and at the change,
# and leaves out those that are the very same derivation. Everything else,
# and any error, runs the test. Nothing is stored.
#   vm-plan.py flake                        the flake reference of every eval and build
#   vm-plan.py eval '<checks>' [commit]     {check: {drv, container, named}}
#   vm-plan.py named <drv> <driver>         fails unless the drv runs that driver
#   vm-plan.py split '<checks>'             what each eval job evaluates
#   vm-plan.py combine '<candidates>' '<eval outputs>' <base commit>
# No token is needed: the evaluated code is a change's own.
import json
import os
import subprocess
import sys

# checks one nix process evaluates: six at a time were killed at 16 GB
CHUNK = 3
# the eval jobs (vm.yml's matrix has as many)
SHARDS = 5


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


def evaluate(checks, ref=None):
    ref = f"{ref or flake()}#checks.x86_64-linux"
    # the evaluated code is a change's own: no token in its environment
    env = {k: v for k, v in os.environ.items() if k not in ("GH_TOKEN", "GITHUB_TOKEN")}
    out = {}
    for i in range(0, len(checks), CHUNK):
        names = " ".join(json.dumps(c) for c in checks[i:i + CHUNK])
        expr = ("cs: builtins.listToAttrs (map (n: let c = cs.${n}; box = c ? config && c.config.containers != { }; in "
                "{ name = n; value = { drv = c.drvPath; container = box; "
                "driver = if box then c.driver.outPath else \"\"; }; }) "
                # a test the change adds is not at main's head
                "(builtins.filter (n: cs ? ${n}) [ " + names + " ]))")
        got = json.loads(run("nix", "eval", "--json", "--no-write-lock-file", ref, "--apply", expr, env=env))
        for name, t in got.items():
            driver = t.pop("driver")
            t["named"] = not t["container"] or named(t["drv"], driver)
            if not t["named"]:
                print(f"::warning::{name}: its derivation does more than run its driver: it always runs", file=sys.stderr)
        out.update(got)
        print(f"evaluated {names}", file=sys.stderr, flush=True)
    return out


def split(checks):
    """what each eval job evaluates, at main's head and at the change: dealt
    round, so every one evaluates about as many. checks come ordered, the
    longest first (vm-order.py), and stay so"""
    return [checks[i::SHARDS] for i in range(SHARDS)]


def combine(candidates, outputs, base):
    """rest: [{check, drv}] to run after all; skipped: {check: base commit}.
    outputs: what the eval jobs printed, shard<n> the change's and base<n>
    main's head's, each a JSON text, or absent when it failed"""
    change, main = {}, {}
    for key, text in outputs.items():
        into = main if key.startswith("base") else change
        try:
            into.update({c: {"drv": t["drv"], "named": t["named"]} for c, t in json.loads(text).items()})
        except (ValueError, KeyError, TypeError, AttributeError):
            continue
    rest, skipped = [], {}
    for c in candidates:
        t = change.get(c)
        if t is None:
            rest.append({"check": c, "drv": ""})
        elif base and t["named"] is True and main.get(c, {}).get("drv") == t["drv"]:
            skipped[c] = base
        else:
            rest.append({"check": c, "drv": t["drv"]})
    return {"rest": rest, "skipped": skipped}


def emit(**values):
    lines = [f"{k}={v if isinstance(v, str) else json.dumps(v, separators=(',', ':'), sort_keys=True)}"
             for k, v in values.items()]
    print("\n".join(lines))


def main():
    cmd, args = sys.argv[1], sys.argv[2:]
    if cmd == "flake":
        print(flake())
    elif cmd == "eval":
        ref = flake(sha=args[1]) if len(args) > 1 else None
        print(json.dumps(evaluate(json.loads(args[0]), ref), separators=(",", ":")))
    elif cmd == "named":
        if not named(args[0], args[1]):
            raise Refused(f"{args[0]} does more than run {args[1]}: this job's run would not be the test")
    elif cmd == "split":
        emit(early=[], candidates=json.loads(args[0]),
             **{f"shard{i}": s for i, s in enumerate(split(json.loads(args[0])))})
    elif cmd == "combine":
        out = combine(json.loads(args[0]), json.loads(args[1]), args[2])
        for t in out["rest"]:
            print(f"{t['check']}: runs", file=sys.stderr)
        for c, sha in out["skipped"].items():
            print(f"{c}: the very derivation of main's head {sha}", file=sys.stderr)
        emit(**out)
    else:
        raise SystemExit(f"vm-plan.py: no command {cmd}")


if __name__ == "__main__":
    try:
        main()
    except Refused as e:
        sys.exit(f"::error::{e}")
