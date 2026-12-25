#!/usr/bin/env python3
# The VM tests, built once for all their jobs (docs/design/ci.md, VM tests).
# One job evaluates and builds every test the run needs and hands on what
# nixpkgs' own cache does not have; a test's job takes its share and runs it,
# and neither evaluates nor builds anything (but ALONE's).
#   vm-plan.py build <dir>   build $CHECKS ([{check, same}]) but those whose machines
#                            are as at a commit of `same`; <dir> is the run's artifact
#   vm-plan.py fetch <dir> <check> <artifact>   that test's part of the artifact, and no more
#   vm-plan.py run <dir> <check> [<part>]   run one from it, or the one part
#                            (`passthru.parts`: each a job of its own)
# Tests: .github/tests/test_vm_plan.py
import collections
import concurrent.futures
import http.client
import io
import json
import os
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request
import zipfile

CACHE = "cache.nixos.org-1:"
# the releases tests' machines take 6 GB each to evaluate: one at a time
HEAVY = threading.Lock()
START = time.time()
# builds GitHub's whole Ubuntu image, 50 minutes and 50 GB for this one test:
# its own job builds it, and no other test waits
ALONE = {"ci-vm-ubuntu-full"}


def sh(*args, **more):
    return subprocess.run(args, check=True, stdout=subprocess.PIPE, text=True, **more).stdout


def flake(root=None, sha=None):
    """The commit alone, not the checkout: the same source in a shallow clone and a whole one"""
    root = root or sh("git", "rev-parse", "--show-toplevel").strip()
    return f"git+file://{root}?shallow=1&rev={sha or sh('git', '-C', root, 'rev-parse', 'HEAD').strip()}"


def evaluated(ref, check):
    at = time.time()
    try:
        return evaluated_(ref, check)
    finally:
        print(f"evaluated {check}: from {at - START:.0f} s, {time.time() - at:.0f} s", flush=True)


def evaluated_(ref, check):
    ask = "c: { test = c.drvPath; drv = c.driver.drvPath; driver = c.driver.outPath; container = c.config.containers != { }; parts = c.config.passthru.parts or [ ]; }"
    args = ["nix", "eval", "--json", "--no-write-lock-file", f"{ref}#checks.x86_64-linux.{check}", "--apply", ask]
    if check.startswith(("releases-", "rollout")):
        with HEAVY:
            return json.loads(sh(*args))
    return json.loads(sh(*args))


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
    """{check: what evaluated() says} of the tests that are not as at a commit of their `same`"""
    ref = flake()
    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        now = pool.map(lambda t: evaluated(ref, t["check"]), asked)
        now = list(now)
        same = pool.map(lambda t, n: any(before(t["check"], c) == n["driver"] for c in t["same"]), asked, now)
        found = {t["check"]: n for t, n, known in zip(asked, now, same, strict=True) if not known}
    more = [c for c, t in found.items() if not only_runs_its_driver(t["test"], t["driver"])]
    if more:
        raise SystemExit(f"::error::{', '.join(more)}: the derivation does more than run its driver")
    print(f"{len(asked)} tests evaluated, {len(found)} to run: {' '.join(found)}", flush=True)
    with open(os.environ["GITHUB_OUTPUT"], "a") as f:
        f.write(f"vm={json.dumps([{'check': c, 'part': p} for c, t in found.items() for p in t['parts'] or ['']])}\n")
    return found


def make(tests):
    more = sh("bash", "tests/prebuilt.sh", "take", "tests/prebuilt.json", f"{os.environ['RUNNER_TEMP']}/prebuilt").strip()
    subprocess.run(["nix", "build", "-L", "--no-link", "--fallback", *(["--option", "extra-substituters", more] if more else []),
                    *(f"{t['drv']}^*" for t in tests)], check=True)


def build(where, asked):
    found = {c: t for c, t in chosen(asked).items() if c not in ALONE}
    os.makedirs(where, exist_ok=True)
    with open(f"{where}/tests.json", "w") as f:
        json.dump(sorted(found), f)
    if not found:
        return
    make(found.values())
    all_of = {c: closure(t["driver"]) for c, t in found.items()}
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


class Artifact(io.RawIOBase):
    """This run's artifact, a zip read where it lies"""

    def __init__(self, number):
        self.number, self.at, self.url = number, 0, None
        about = json.loads(self.api("").read())
        if str(about["workflow_run"]["id"]) != os.environ["GITHUB_RUN_ID"]:
            raise SystemExit(f"::error::artifact {number} is another run's")
        self.size = about["size_in_bytes"]

    def api(self, more):
        ask = urllib.request.Request(f"https://api.github.com/repos/{os.environ['GITHUB_REPOSITORY']}/actions/artifacts/{self.number}{more}",
                                     headers={"Authorization": f"Bearer {os.environ['GH_TOKEN']}"})
        return urllib.request.build_opener(Stay).open(ask, timeout=60)

    def part(self, start, end):
        if not self.url:
            self.url = self.api("/zip").headers["Location"]
        ask = urllib.request.Request(self.url, headers={"Range": f"bytes={start}-{end - 1}"})
        with urllib.request.urlopen(ask, timeout=60) as r:
            return r.read()

    def readinto(self, into):
        end = min(self.at + len(into), self.size)
        for wait in (1, 5, 20, 60, None):
            try:
                got = self.part(self.at, end) if end > self.at else b""
                if len(got) == end - self.at:
                    break
                why = f"{len(got)} bytes of {end - self.at}"
            except (OSError, http.client.HTTPException) as e:
                why = e
            # the address holds for a while only
            self.url = None
            if wait is None:
                raise SystemExit(f"::error::the artifact could not be read: {why}")
            print(f"read again: {why}", flush=True)
            time.sleep(wait)
        into[:len(got)] = got
        self.at = end
        return len(got)

    def seek(self, to, whence=0):
        self.at = (0, self.at, self.size)[whence] + to
        return self.at

    def tell(self):
        return self.at

    def readable(self):
        return True

    seekable = readable


class Stay(urllib.request.HTTPRedirectHandler):
    """The address the answer names, not what lies there: the token is not for it"""

    def http_error_302(self, req, fp, code, msg, headers):
        return fp


def fetch(where, check, number):
    if check in ALONE:
        return
    # zipfile holds every file against its checksum
    with zipfile.ZipFile(io.BufferedReader(Artifact(number), 32 << 20)) as z:
        z.extract(f"{check}.json", where)
        with open(f"{where}/{check}.json") as f:
            shares = [f"{i}.zst" for i in json.load(f)["shares"]]
        z.extractall(where, shares)
        print(f"{sum(z.getinfo(s).file_size for s in shares) / 1e9:.2f} GB in {len(shares)} files")


def run(where, check, part=""):
    if "GH_TOKEN" in os.environ or sh("nix", "config", "show", "access-tokens").strip():
        raise SystemExit("::error::the test would see the job's token")
    if check in ALONE:
        t = {**evaluated(flake(), check), "cached": [], "shares": []}
        make([t])
    else:
        with open(f"{where}/{check}.json") as f:
            t = json.load(f)
    # a lookup the cache drops is asked for again, not remembered as a miss
    for left in (2, 1, 0) if t["cached"] else ():
        got = subprocess.run(["nix", "copy", "--option", "narinfo-cache-negative-ttl", "0", "--from", "https://cache.nixos.org", "--stdin"],
                             input="\n".join(t["cached"]), text=True, check=not left)
        if not got.returncode:
            break
    for i in t["shares"]:
        subprocess.run(f"zstd -dcq '{where}/{i}.zst' | sudo \"$(command -v nix-store)\" --import > /dev/null", shell=True, check=True)
    here = os.environ["RUNNER_TEMP"]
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
    if sys.argv[1] == "build":
        build(os.path.abspath(sys.argv[2]), json.loads(os.environ["CHECKS"]))
    elif sys.argv[1] == "fetch":
        fetch(os.path.abspath(sys.argv[2]), *sys.argv[3:])
    else:
        run(os.path.abspath(sys.argv[2]), *sys.argv[3:])
