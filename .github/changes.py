#!/usr/bin/env python3
# Which jobs a run needs (docs/design/ci.md). Every gated workflow's first job
# asks:   changes.py <app|os|storage|proofs|vm>
# and gets lines for $GITHUB_OUTPUT. (`steps`: os.yml's checks, about its own.)
# - The queue's run (BASE says what it is built on) asks for what differs.
# - A dispatch without a base, the complete run a release needs, asks for all.
# - A run for main (a push, the daily run, the queue's dispatch after a merge)
#   tests nothing: mode=cache, it builds what later runs restore.
# - One started by hand for ONLY one system plans its jobs, passed before or
#   not, and its title keeps it from passing anything itself.
# - The Mac's run of main's newest tip (ONLY=mac, started after every merge)
#   tests the Mac: a queued change does only when it alters code for one.
# Then one rule leaves out what already passed: a job does not run when it
# passed, in a run of this repository, on a commit that differs from this one
# in nothing the job reads. GitHub's own record of the runs says so, nothing is
# stored; a doubt, or an answer GitHub does not give, runs the job.
# Tests: .github/tests/test_changes.py
import contextlib
import datetime
import functools
import json
import os
import re
import subprocess
import sys
import threading
import tomllib

import units
from units import matches

ROOT = units.ROOT
# how far back a pass counts: the toolchains and the runners move on
DAYS, RUNS = 7, 100
COMMIT = re.compile(r"[0-9a-f]{40}")
# the step that ran a VM test, as vm-plan.py names it: the test, its part, the
# hash of its machines
STEP = re.compile(r"([a-z0-9-]+(?: \([\w-]+\))?) ([a-z0-9]{32})")

# what decides what runs: a pass from before a change here counts for nothing,
# but a VM test's, which its machines' hash decides
PLAN = [".github/changes.py", ".github/units.py"]
SETUP = [".github/apt-update.sh", ".github/apt-install.sh", ".github/actions/apt", ".github/actions/cargo-cache",
         ".github/actions/cargo-unify", ".github/actions/rust"]
# what the app's jobs are, beside the units they test
APP = SETUP + [".github/workflows/app.yml", ".github/app-build.sh", ".github/test-run.py"]
NOTES = ["*.md", "docs", "proofs"]

NAMES, DEPS = units.graph()
DIRS = {name: d for d, name in NAMES.items()}


def closure(names):
    return sorted({p for n in names for p in units.reads(DIRS[n], DEPS)} - set(units.EVERYTHING))


RUST = ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".github/actions/rust"]
# storage.yml tests these, in both builds, and app.yml's linux job leaves them to it
STORAGE = ["commonty-storage-core", "commonty-storage", "commonty-storage-net", "commonty-network", "commonty-transport",
           "commonty-records", "commonty-records-rules", "commonty-records-store", "commonty-records-sim",
           "commonty-drive", "commonty-sim", "commonty-storage-sim"]
# what Windows and the Macs test (typewin reads a field of a real Windows in its test)
DESKTOP = sorted(n for n, d in DIRS.items() if d.startswith("app/") or n in ("commonty-backup", "commonty-loopback", "commonty-passwords", "commonty-voice-typewin"))
# core/ci's crates the Windows guest runs
CI_WINDOWS = ["commonty-ci-executor", "commonty-ci-client", "commonty-ci-core", "commonty-ci-workflow"]
# the Rust the Lean in proofs/code is extracted from (proofs/code/extract-*.sh)
EXTRACTED = ["core/storage/core", "core/accounts/core", "core/mail/core", "core/control", "core/updates/core", "core/ci/core",
             "core/records/rules"]

# what each job that runs whole or not at all reads, by workflow and job name
JOBS = {
    "app": {"android": RUST + closure(["commonty-app"]) + SETUP + [".github/workflows/app.yml"]},
    "os": {
        # the translator's native libraries take long to build: only for its own files
        "translate": ["core/translate", "app/android.nix", "flake.lock", ".github/workflows/os.yml"],
        "ci-windows": RUST + closure(CI_WINDOWS) + [".github/workflows/os.yml"],
        # half an hour of its own, the app's device crate and a month on a made-up clock
        "friends": RUST + closure(["commonty-app-people", "commonty-accounts-worker"])
                   + ["tests/friends-whole", "core/accounts/worker.nix", "core/rust.nix", "Cargo.nix", "flake.nix", "flake.lock",
                      "tests/default.nix", ".github/actions/nix-crates", ".github/workflows/os.yml"],
        "engine": closure(["commonty-ci-executor"]) + ["core/ci", ".github/workflows", ".github/actions", "tests/ci/plan-repository.sh"],
    },
    "storage": {"tests": RUST + closure(STORAGE + ["commonty-git", "commonty-git-testing"]) + SETUP
                + [".github/test-run.py", ".github/storage/speed.py", ".github/workflows/storage.yml"]},
    "proofs": {
        "current": EXTRACTED + ["proofs/code", ".github/workflows/proofs.yml"],
        "models": ["proofs/model", ".github/workflows/proofs.yml"],
        "code": ["proofs/code", "proofs/model", ".github/workflows/proofs.yml"],
    },
}
# steps of os.yml's checks that a change to other files cannot end differently:
# the tests that evaluate every check for its kind, and the disk keys' power cuts
STEPS = {"flake": ["*.nix", "flake.lock", "*.json", "*.toml", "Cargo.lock", "*SOURCE_HASHES", ".github"],
         "disks": ["os/base/disks", "tests/disks", ".github"]}
# a storage change starts storage.yml; one to Git alone does not, though its
# test over that storage is there
ASKED_BY = {("storage", "tests"): RUST + closure(STORAGE) + [".github/test-run.py", ".github/workflows/storage.yml"]}

# what runs a VM test
VM_JOB = [".github/actions/vm-test", ".github/vm-plan.py", ".github/kept.py", ".github/workflows/vm.yml", ".github/apt-install.sh"]
# the VM tests (tests/default.nix, by folder) a change starts in the queue, by
# the longest path that holds the file. A path that is not here starts none in
# a crate that is in no box (boxes, below), those of the box's crates built from
# it in one that is, and all anywhere else. Of those, only the ones whose
# machines the change alters run (vm-plan.py)
AREAS = {
    ".github": [], "app": [], "app/agent": ["git"], "fleet/fleet.json": ["access", "install"],
    "core/storage": ["storage"], "os/services/storage": ["storage"], "workers/storage": ["storage"],
    "core/backup": ["backup"], "core/transport": ["transport"], "core/network": ["network"], "core/feed": ["network"],
    "core/git": ["git"], "os/services/git": ["git"], "core/mail": ["mail"], "os/services/mail": ["mail"], "workers/mail": ["mail"],
    "core/movies": ["movies"], "os/services/movies": ["movies"], "core/games": ["games"],
    # every service's sign-in; what it changes for one shows in that one's promises
    "core/accounts": ["access", "control"], "core/held": ["git"],
    "core/control": ["control"], "os/services/control": ["control"], "core/ci": ["ci"], "os/services/ci": ["ci"],
    # no VM test has a machine with it (test_changes.py)
    "core/buckets": [],
    "core/compute": ["compute", "games"], "os/services/compute": ["compute", "games"], "os/services/images": ["compute"],
    "core/vmm": ["ci", "compute", "games"], "core/monty": [], "core/translate": [], "core/updates": ["updates"],
    "core/cli": ["access", "alerts", "disks", "install", "memory", "updates"],
    "os/base/access": ["access"], "os/base/alerts": ["alerts", "memory"], "os/base/disks": ["disks", "install"],
    "os/base/updates": ["updates"], "os/installer": ["install"],
    "workers/alerts": ["alerts", "updates"], "workers/unlock": ["disks", "alerts", "updates"], "workers/site": [],
    "workers/status": [], "workers/budget": [], "workers/crash": [], "workers/assetlinks": [],
    "tests/ci/queue.sh": [], "tests/ci/queue-github.py": [], "tests/ci/plan-repository.sh": [],
}
# the full Ubuntu image, 50 minutes to build, and what it is made from: a
# change to that starts its test, and nothing else does, a complete run
# neither. A box may offer the image only once it passed by hand (os.yml, boxes)
IMAGE = "ci-vm-ubuntu-full"
IMAGE_READS = ["core/ci/images/ubuntu-full", "core/ci/images/ubuntu-fetch.nix", "tests/ci/ci-vm-ubuntu-full.nix"]
# half an hour and more each: the queue starts one only when its own files
# change, the complete run always
LONG = ["storage-mixed", "releases-restart", "releases-switch"]
# code for one desktop system: Windows and a Mac test a queued change that
# touches a file with some, or what every system's build is made from. The
# complete run tests every change on all of them
DESKTOP_CFG = re.compile(r"""\bcfg!?\s*\([^\n]*?(\bwindows\b|\bunix\b|target_os\s*=\s*"(linux|macos|windows)"
                         |\btarget_(family|vendor|env|arch|pointer_width|endian)\b)
                         |\bos::(unix|linux|windows|macos|fd)\b|\b(libc|windows_sys|windows|objc2)::""", re.VERBOSE)

# code for a Mac: its items say so, or leave out both other systems
MAC_CODE = re.compile(r"""["']macos["']|\btarget_vendor\s*=\s*"apple"|\bos::macos\b|\b(objc2|security_framework|core_foundation)\w*::
                      |\bnot\(\s*any\((?=[^)]*\bwindows\b)(?=[^)]*"linux")[^)]*\)""", re.VERBOSE)


def needs(files, prefixes):
    return any(matches(f, p) for f in files for p in prefixes)


def git(*args):
    r = subprocess.run(["git", *args], capture_output=True, text=True, cwd=ROOT)
    return r.stdout if r.returncode == 0 else None


def gh(path, key):
    """A list of GitHub's; empty, so that everything runs, when it does not answer"""
    try:
        r = subprocess.run(["gh", "api", f"repos/{os.environ['GITHUB_REPOSITORY']}/{path}"], capture_output=True, text=True, timeout=60)
        return json.loads(r.stdout)[key]
    except (KeyError, ValueError, subprocess.SubprocessError) as e:
        print(f"::warning::GitHub's record was not read, so what it would leave out runs: {path}: {e!r}", file=sys.stderr)
        return []


@functools.cache
def between(a, b):
    """The files two commits' trees differ in; None when GitHub gives no such commit"""
    for c in (a, b):
        if git("cat-file", "-e", f"{c}^{{commit}}") is None:
            git("fetch", "-q", "--no-tags", "--filter=blob:none", "origin", c)
    out = git("diff", "--name-only", "--no-renames", a, b)
    return None if out is None else out.splitlines()


def tests(text=None):
    """Every VM test -> its folder, from tests/default.nix"""
    text = text or open(os.path.join(ROOT, "tests/default.nix")).read()
    text = text[text.index("\nin\n{\n"):]
    out = dict(re.findall(r'(?m)^  ([a-z0-9-]+) = (?:vm|fromEnrolled|fromEnrolledFor \d+) "([a-z]+)"', text))
    # the let's, passed on by name
    out.update((n, "install") for line in re.findall(r"(?m)^  inherit ([a-z0-9 -]+);", text) for n in line.split())
    return out


def redefined(base, head):
    """The names whose definition in tests/default.nix a change alters; None: what they share"""
    def parts(commit):
        text = re.sub(r"(?m)^ *#.*\n", "", git("show", f"{commit}:tests/default.nix") or "")
        shared, _, own = text.partition("\nin\n{\n")
        own = dict(re.findall(r"(?ms)^  ([\w-]+) =(.*?)(?=^  [\w-]+ =|^  inherit |^}|\Z)", own))
        return shared, own
    (shared, old), (still, new) = parts(base), parts(head)
    return {n for n in {*old, *new} if old.get(n) != new.get(n)} if new and shared == still else None


class Run:
    """An earlier run of a workflow that tested something"""

    def __init__(self, r, workflow):
        self.id, self.sha = r["id"], r["head_sha"]
        self.base = r["display_title"].partition(" queue/base ")[2]
        # the one VM test a run by hand is of (vm.yml)
        by_hand = re.fullmatch(r"vm by hand ([a-z0-9-]+)", r["display_title"]) if workflow == "vm" else None
        self.only = by_hand and by_hand[1]
        # any other run that counts is named for its workflow alone, or with the
        # commit it is measured against; main's Mac passes the one job it runs
        self.counts = by_hand is not None or (workflow, r["display_title"]) == ("app", MAC) or re.fullmatch(rf"{workflow}( queue/base [0-9a-f]{{40}})?", r["display_title"]) is not None
        # one for main after a merge built its caches and tested nothing
        self.cache = r["head_branch"] == "main" and self.base != ""

    @functools.cached_property
    def jobs(self):
        return gh(f"actions/runs/{self.id}/jobs?per_page=100", "jobs")

    @functools.cached_property
    def vm_tests(self):
        """What its VM tests' steps say: name -> (the hash of its machines, whether it passed)"""
        steps = [(STEP.fullmatch(s["name"]), s["conclusion"]) for j in self.jobs for s in j.get("steps") or []]
        return {m[1]: (m[2], ended == "success") for m, ended in steps if m and ended in ("success", "failure")}

    def said(self, job):
        """True, False, or None when it did not run: a matrix by its id, or one of its jobs by its name"""
        ran = [j for j in self.jobs if (j["name"] == job or j["name"].startswith(f"{job} (")) and j["conclusion"] != "skipped"]
        ended = {j["conclusion"] for j in ran}
        return False if ended & {"failure", "timed_out"} else True if ended == {"success"} else None


class History:
    def __init__(self, workflow, head):
        self.workflow, self.head = workflow, head

    @functools.cached_property
    def runs(self):
        since = datetime.date.today() - datetime.timedelta(days=DAYS)
        got = gh(f"actions/workflows/{self.workflow}.yml/runs?event=workflow_dispatch&created=%3E%3D{since}&per_page={RUNS}", "workflow_runs")
        # never a pull request's or a fork's
        mine = [Run(r, self.workflow) for r in got if r["head_repository"]["id"] == r["repository"]["id"]]
        return sorted((r for r in mine if not r.cache and r.counts and str(r.id) != os.environ.get("GITHUB_RUN_ID")), key=lambda r: -r.id)

    def last(self, job, reads, tested=lambda run: True, decides=PLAN):
        """The newest run that says how this job ends on what it reads now, and what it said"""
        for run in self.runs:
            # git's answer first: it costs nothing, GitHub's a call a run
            differ = between(run.sha, self.head)
            if differ is None or needs(differ, [*reads, *decides]):
                continue
            said = run.said(job)
            if said is not None and tested(run):
                return run, said
        return None, False

    def vm_tests(self):
        """The runs whose VM tests ran as they would now, the newest first"""
        some = [r for r in self.runs if (d := between(r.sha, self.head)) is not None and not needs(d, VM_JOB)]
        # a call a run, a few at a time (no concurrent.futures: queue.py is ours here)
        def read(mine):
            for r in mine:
                r.vm_tests
        readers = [threading.Thread(target=read, args=(some[n::8],)) for n in range(8)]
        for t in readers:
            t.start()
        for t in readers:
            t.join()
        return some

    def passed(self, job, reads, tested=lambda run: True):
        return self.last(job, reads, tested)[1]


def asked(base, head):
    """The files a run tests the change of; None: everything"""
    return between(base, head) if base else None


APP_YML, WALK_RS = ".github/workflows/app.yml", "app/tauri/src/walk.rs"
APP_JOBS = {"linux", "walk-build", "walk", "platforms", "platforms-lint", "android"}


def jobs_changed(base, head):
    """The jobs of app.yml that differ; None: what all of them share does, or a job this does not know"""
    def of(commit):
        top, _, rest = (git("show", f"{commit}:{APP_YML}") or "").partition("\njobs:\n")
        # the comments above a job are its own
        parts = re.split(r"(?m)^((?:  #.*\n)*  [\w-]+:\n)", rest)
        jobs = {re.search(r"(?m)^  ([\w-]+):", name)[1]: name + body for name, body in zip(parts[1::2], parts[2::2])}
        return re.sub(r"(?m)^#.*\n", "", top + parts[0]), {n: re.sub(r"(?m)^ *#.*\n", "", t) for n, t in jobs.items()}
    (top, was), (still, now) = of(base), of(head)
    changed = {n for n in {*was, *now} if was.get(n) != now.get(n)}
    return changed if was and top == still and changed <= APP_JOBS else None


def steps_changed(base, head):
    """The sections of the walk's steps that differ in walk.rs; None: something else in it does"""
    def of(commit):
        text = git("show", f"{commit}:{WALK_RS}") or ""
        starts = {n: s for table in re.findall(r"(?ms)^const \w+_SECTIONS: .*?^\];", text) for n, s in re.findall(r'\("(\w+)", "([\w-]+)"\)', table)}
        rest, steps, at = [], [], None
        for line in text.splitlines():
            step = re.match(r'        s\("(\w+)", ', line)
            if re.match(r"fn (desktop|phone)\(\) -> Vec<Step> \{", line):
                at = "shell"
            elif line.startswith("}"):
                at = None
            elif at and step:
                at = starts.get(step[1], at)
            if at and line.startswith("        ") and (step or steps and steps[-1][0] == at):
                steps.append((at, line))
            else:
                rest.append(line)
        return rest, steps
    (rest, was), (still, now) = of(base), of(head)
    if not was or rest != still:
        return None
    changed = {s for s in {s for s, _ in was + now} if [t for a, t in was if a == s] != [t for a, t in now if a == s]}
    # every section starts from the shell, and the organisation's from Settings
    return None if "shell" in changed else changed | ({"org"} if "settings" in changed else set())


@functools.cache
def units_of(base, head):
    """What the app's jobs test of a change (units.plan). A file they all share
    counts for what differs in it: the lock and the manifest for the crates that
    use it, app.yml for its jobs, walk.rs for its steps"""
    files = asked(base, head)
    if files is None:
        return {**units.plan(None, NAMES, DEPS), "desktop": list(DESKTOP), "files": None, "jobs": set()}
    whole, walked = set(), {}
    if APP_YML in files and (jobs := jobs_changed(base, head)) is not None:
        files, whole = [f for f in files if f != APP_YML], jobs
    if needs(files, SETUP):
        whole = whole | {"linux"}
    if {*files} & {*SHARED[:2]} and (reached := shared(base, head, DIRS.values(), own=True)) is not None:
        files = [f for f in files if f not in SHARED[:2]] + [f"{d}/Cargo.toml" for d in reached]
    if WALK_RS in files and (some := steps_changed(base, head)) is not None:
        walked = {WALK_RS: some}
    plan, all_of = units.plan(files, NAMES, DEPS, walked), units.plan(None, NAMES, DEPS)
    desktop = list(DESKTOP) if whole & {"platforms", "platforms-lint"} else desktop_units(plan)
    if "linux" in whole:
        plan = {**plan, "units": all_of["units"], "audits": []}
    if whole & {"walk-build", "walk"}:
        plan = {**plan, "sections": all_of["sections"], "walk": True}
    return {**plan, "desktop": desktop, "files": files, "jobs": whole}


# what a Mac and Windows run of the app itself, whatever it is written in
STARTED = ["app/tauri/src/smoke.rs", "app/tauri/src/doortest.rs", "app/tauri/tauri.conf.json", "app/tauri/capabilities", "app/tauri/icons"]


def for_one_system(f, base, head, code=DESKTOP_CFG):
    """Whether what a change alters in a Rust file, by its top-level items, has code for one desktop system"""
    def of(commit):
        out = [""]
        for line in (git("show", f"{commit}:{f}") or "").splitlines():
            # an item's attributes and comments are before it
            if line[:1].strip() and line[0] not in ")]}" and not re.match(r"\s*(#|//)", out[-1].rpartition("\n")[2] or "x"):
                out.append("")
            out[-1] += "\n" + line
        return out
    was, now = of(base), of(head)
    return any(code.search(i) for i in [i for i in was if i not in now] + [i for i in now if i not in was])


def platform_change(files, base, head):
    """Whether a change can end differently on another desktop system"""
    crates = [d for n in DESKTOP for d in units.reads(DIRS[n], DEPS)]
    for f in files:
        if f in RUST or f == APP_YML or needs([f], STARTED):
            return True
        if not needs([f], crates):
            continue
        if f.endswith(("/Cargo.toml", "/build.rs")):
            return True
        # the window walk runs on Linux only
        if f.endswith(".rs") and not f.startswith("app/tauri/src/walk") and for_one_system(f, base, head):
            return True
    return False


def mac_change(files, base, head):
    """Whether a change alters code only a Mac runs"""
    crates = [d for n in DESKTOP for d in units.reads(DIRS[n], DEPS)]

    def tables(commit, f):
        """A manifest's tables for a Mac"""
        text = git("show", f"{commit}:{f}") or ""
        return [t for t in re.split(r"(?m)^(?=\[)", text) if MAC_CODE.search(t.partition("\n")[0])]
    for f in files:
        # the walk too: it runs on Linux, and the Mac's clippy reads it
        if not needs([f], crates):
            continue
        if f.endswith("/Cargo.toml") and tables(base, f) != tables(head, f):
            return True
        if f.endswith(".rs") and (re.search(r"(^|[/_])mac(os)?[_.][^/]*$", f) or for_one_system(f, base, head, MAC_CODE)):
            return True
    return False


def desktop_units(plan):
    """What Windows and the Macs test: the desktop units a change touches, or
    all of them; units started only for their audits never stand in for those"""
    audits = plan.get("audits", [])
    some = [n for n in plan["units"] if n in DESKTOP and n not in audits] or list(DESKTOP)
    return some + [n for n in audits if n in DESKTOP and n not in some]


# the jobs a run by hand for one system plans (app.yml, `only`), and what the
# others' say when they have nothing to do
ONLY = {"windows": {"platforms", "lint"}, "linux": {"linux", "app_build", "walk"}, "android": {"android"}}
# and main's own for its Mac, by its title
MAC = "app the Mac on main"
NOTHING = {"linux": "", "app_build": False, "walk": "[]", "platforms": "[]", "lint": "", "android": False}


def vouches(run, what, name):
    """Whether another run tested a unit: a complete run every one, a queue run its plan's"""
    if run.base and (not COMMIT.fullmatch(run.base) or between(run.base, run.sha) is None):
        return False
    return name in units_of(run.base, run.sha)[what]


def app(base, head, mode, event, only=""):
    out = {}
    linux = sorted(set(NAMES.values()) - set(STORAGE))
    systems = ["windows-latest", "macos-latest", "macos-15-intel"]
    if mode == "cache":
        # the Mac's own run of main's tip keeps its build; the Intel one, which
        # only a complete run tests, has a daily one
        systems = systems[2:] if event == "schedule" else systems[:1]
        return {"linux": " ".join(linux), "app_build": True, "walk": "[]", "lint": "", "android": True,
                "platforms": json.dumps([{"os": s, "units": " ".join(DESKTOP)} for s in systems])}
    past = History("app", head)
    if only == "mac":
        some = [n for n in DESKTOP if not past.passed(f"platforms ({systems[1]})", units.reads(DIRS[n], DEPS) + APP, lambda run: vouches(run, "desktop", n))]
        return NOTHING | {"platforms": json.dumps([{"os": systems[1], "units": " ".join(some)}] if some else [])}
    if only:
        past.runs = []  # asked for by name: it runs, whatever passed
    files, plan = asked(base, head), units_of(base, head)
    def left(job, names, what="desktop"):
        return [n for n in names if not past.passed(job, units.reads(DIRS[n], DEPS) + APP, lambda run: vouches(run, what, n))]

    out["linux"] = left("linux", [n for n in plan["units"] if n in linux], "units")
    # the window and the commands, which the app's and Git's tests run
    out["app_build"] = any(DIRS[n].startswith(("app/", "core/git", "core/cli", "core/loopback")) for n in out["linux"] if n not in plan["audits"])
    out["linux"] = " ".join(out["linux"])
    window = units.reads("app/tauri", DEPS) + ["tests/photos/samples.sh", "tests/movies/walk-film.sh"] + APP
    sections = [s for s in (plan["sections"] if plan["walk"] else [])
                if not past.passed("walk", window, lambda run: vouches(run, "sections", s))]
    beside = [t for t in plan["beside"] if not past.passed("walk", window, lambda run: vouches(run, "beside", t))]
    out["walk"] = json.dumps(units.shards(sections, beside))
    some = plan["desktop"]
    if files is not None:
        # a Mac only for a Mac's code: main's own run tests the rest. The two
        # share their code, so the Intel one tests a complete run
        mac = "platforms" in plan["jobs"] or APP_YML in plan["files"] or mac_change(plan["files"], base, head)
        other = mac or only or "platforms-lint" in plan["jobs"] or platform_change(plan["files"], base, head)
        systems = systems[:2] if mac else systems[:1] if other else []
    jobs = [{"os": s, "units": " ".join(left(f"platforms ({s})", some))} for s in systems]
    out["platforms"] = json.dumps([j for j in jobs if j["units"]])
    out["lint"] = " ".join(left("platforms-lint", some)) if systems else ""
    if only == "windows":
        out["platforms"] = json.dumps([j for j in jobs if j["os"] == "windows-latest"])
    reads = JOBS["app"]["android"]
    # no page can change what clippy says
    out["android"] = (files is None or "android" in plan["jobs"] or needs([f for f in plan["files"] if not needs([f], NOTES + units.PAGES)], reads)) and not past.passed("android", reads)
    if only:
        out = NOTHING | {k: v for k, v in out.items() if k in ONLY[only]} | ({"android": True} if only == "android" else {})
    return out


def whole(workflow, base, head):
    """The jobs that run whole or not at all"""
    files, past = asked(base, head), History(workflow, head)
    return {job.replace("-", "_"): (files is None or needs(files, ASKED_BY.get((workflow, job), reads))) and not past.passed(job, reads)
            for job, reads in JOBS[workflow].items()}


def steps(base, head):
    files = asked(base, head)
    return {step: files is None or needs(files, reads) for step, reads in STEPS.items()}


@functools.cache
def boxes():
    """The crates a box or a VM test's machine is built from, and what their Nix files read"""
    def under(d):
        return [os.path.relpath(os.path.join(at, f), ROOT) for at, _, fs in os.walk(os.path.join(ROOT, d)) for f in fs]
    names, deps = units.graph(("dependencies", "build-dependencies"))
    read, crates = set(), set()
    # a package of the flake's, asked for by its name there, may hold more
    # crates than are named where it is used
    with open(os.path.join(ROOT, "flake.nix")) as t:
        packages = re.findall(r"(?m)^ *([\w-]+) = [^\n]*callPackage (\./[\w./-]+)", t.read())
    files = [f for d in ["os", "tests/lib"] + [f"tests/{t}" for t in {*tests().values()}] for f in under(d)]
    while files:
        f = os.path.normpath(files.pop())
        f = os.path.join(f, "default.nix") if os.path.isfile(os.path.join(ROOT, f, "default.nix")) else f
        # Cargo.nix names every crate there is
        if f in read or f in SHARED or f.startswith(".."):
            continue
        read.add(f)
        if not f.endswith(".nix") or not os.path.isfile(os.path.join(ROOT, f)):
            continue
        with open(os.path.join(ROOT, f)) as t:
            nix = re.sub(r"(?m)#.*$", "", t.read())
        files += [os.path.join(os.path.dirname(f), p) for p in re.findall(r"(?<![\w$}])(\.\.?/[\w./-]+)", nix)]
        files += [p for name, p in packages if re.search(rf"\.{name}(?![\w-])", nix)]
        named = {*re.findall(r"(?<![\w-])commonty(?:-[a-z0-9]+)*(?![\w-])", nix)}
        todo = [d for d, n in names.items() if n in named]
        while todo:
            d = todo.pop()
            if d not in crates:
                crates.add(d)
                todo += deps[d]
    return crates, read, deps


# what the whole workspace shares: it counts by what a box's crates use of it
SHARED = ["Cargo.toml", "Cargo.lock", "Cargo.nix"]


def shared(base, head, crates, own=False):
    """The crates that a change to the workspace's lock or manifest reaches; None: any.
    own: not through another of ours, whose dependents its plan starts"""

    def of(commit):
        root, lock = (tomllib.loads(git("show", f"{commit}:{f}") or "") for f in SHARED[:2])
        there = {}
        for p in lock.get("package", []):
            there.setdefault(p["name"], []).append(p)

        def one(said):
            name, version, source = (said.split(" ", 2) + ["", ""])[:3]
            return next(p for p in there[name] if version in ("", p["version"]) and source in ("", f"({p.get('source')})"))

        def reached(name):
            out, todo = {}, [name]
            while todo:
                p = one(todo.pop())
                key = (p["name"], p["version"], p.get("source"))
                if key not in out:
                    on = [one(d) for d in p.get("dependencies", [])]
                    out[key] = (p.get("checksum"), sorted((q["name"], q["version"], q.get("source", "")) for q in on))
                    todo += [d for d in p.get("dependencies", []) if not own or one(d).get("source")]
            return out
        uses = root.get("workspace", {})
        uses.pop("members", None)
        return uses.pop("dependencies", {}), root, reached

    (was, rest, old), (now, still, new) = of(base), of(head)
    if not rest or rest != still:
        return None
    altered, out = {n for n in {*was, *now} if was.get(n) != now.get(n)}, set()
    for d in crates:
        try:
            if old(NAMES[d]) != new(NAMES[d]) or altered & set(re.findall(r"(?m)^\"?([\w-]+)", git("show", f"{head}:{d}/Cargo.toml") or "")):
                out.add(d)
        except (KeyError, StopIteration):
            out.add(d)
    return out


def repinned(base, head):
    """The Nix files that name a plain source (flake = false) whose pin a change moves; None: it changes more"""
    lock, text = [json.loads(git("show", f"{c}:flake.lock") or "{}") for c in (base, head)], [git("show", f"{c}:flake.nix") or "" for c in (base, head)]
    was, now = (x.pop("nodes", {}) for x in lock)
    moved = {n for n in {*was, *now} if was.get(n) != now.get(n)}
    if not moved or lock[0] != lock[1] or not all(was.get(n, {}).get("flake") is now.get(n, {}).get("flake") is False for n in moved):
        return None
    for n in moved:
        # every reader is found by the name, so the lock's has to be the flake's
        if now["root"]["inputs"].get(n) != n:
            return None
        text = [re.sub(rf"(?m)^    {n}\.url = .*\n", "", t) for t in text]
    if text[0] != text[1]:
        return None
    names = "|".join(moved)
    named = re.compile(rf"\binputs\.({names})\b|\(inputs\)[^;]*\b({names})\b")
    return {f for f in (git("ls-tree", "-r", "--name-only", head) or "").splitlines() if f.endswith(".nix") and named.search(git("show", f"{head}:{f}") or "")} or None


def areas(files):
    """The folders of VM tests a change starts; None: all of them"""
    files = [f for f in files if not needs([f], NOTES)]
    if needs(files, VM_JOB):
        return None
    # a changed promise reaches every unit that depends on it
    touched = units.plan([f for f in files if f not in units.EVERYTHING], NAMES, DEPS)
    names = {n for n in touched["units"]} - {n for n in touched["touched"]}
    out = set()
    for f in files + [f"{DIRS[n]}/src" for n in names]:
        hit = max((p for p in AREAS if matches(f, p)), key=len, default=None)
        if hit is not None:
            out.update(AREAS[hit])
        elif f.startswith("tests/") and not f.startswith("tests/lib/"):
            # a folder of VM tests, or a check's own files
            out.update({f.split("/")[1]} & {*tests().values()})
        else:
            some = unplaced(f)
            if some is None:
                return None
            out.update(some)
    return out


def unplaced(f):
    """The folders for a file no area names, by its crate; None: all of them"""
    crates, read, deps = boxes()
    d = units.unit_of(f, DIRS.values())
    if d is None or any(matches(f, p) for p in read if p != d):
        return None
    if d not in crates:
        return set()
    users = units.up([d], units.dependents(deps)) & crates
    hits = [max((p for p in AREAS if matches(u, p)), key=len, default=None) for u in users]
    return {a for p in hits if p for a in AREAS[p]} or None


def unread(files):
    """Those no VM test's machine is made from. A test is worked out in a tree
    without them (vm-plan.py), so one that is read after all fails there"""
    crates, read, _ = boxes()
    site = [f"app/{p}" for p in re.findall(r"\$\{\./([^}]+)\}", open(os.path.join(ROOT, "app/git-site.nix")).read())]

    def out(f):
        if needs([f], VM_JOB + ["*Cargo.toml", "*.nix"]):
            return False
        if needs([f], ["docs", "proofs", ".github"]):
            return True
        if needs([f], [*site, *read]):
            return False
        unit = units.unit_of(f, DIRS.values())
        return unit not in crates if unit else f.startswith("app/")
    return [f for f in files if out(f)]


def vm(base, head):
    if os.environ.get("ONLY"):
        return {"vm": json.dumps([{**t, "same": [], "passed": []} for t in parts_of([os.environ["ONLY"]], tests())])}
    files, past, all_tests = asked(base, head), History("vm", head), tests()
    names = [n for n in all_tests if not n.startswith("ci-vm-windows") and n != IMAGE]
    if files is not None:
        changed = redefined(base, head) if "tests/default.nix" in files else set()
        readers = repinned(base, head) if {*files} & {"flake.nix", "flake.lock"} else set()
        if readers is not None:
            files = [f for f in files if f not in ("flake.nix", "flake.lock")]
        rest = [f for f in files if f not in ["tests/default.nix"] + SHARED]
        if readers:
            rest += sorted(readers - {"tests/default.nix"})
        # Cargo.nix is made from the lock and the manifests; alone, by another crate2nix
        reached = shared(base, head, boxes()[0]) if {*files} & {*SHARED[:2]} else None if "Cargo.nix" in files and not needs(files, ["*Cargo.toml"]) else set()
        some = None if changed is None or reached is None else areas(rest + [f"{d}/Cargo.lock" for d in reached])
        own = (changed or set()) | {n for n in names if any(re.fullmatch(rf"tests/{all_tests[n]}/({all_tests[n]}-)?{n.removeprefix(all_tests[n] + '-')}\.(nix|py)", f) for f in files)}
        names = [n for n in names if n in own or n not in LONG and (some is None or all_tests[n] in some)]
        names += [IMAGE] if needs(files, IMAGE_READS) else []
    runs, out = past.vm_tests(), []
    for t in parts_of(sorted(names), all_tests):
        said = [(r, *r.vm_tests[t["name"]]) for r in runs if r.only in (None, t["check"]) and t["name"] in r.vm_tests]
        if said and said[0][2]:
            since = between(said[0][0].sha, head)
            if not {f for f in since if not needs([f], NOTES)} - {*unread(since)}:
                continue
        # else its machines decide (vm-plan.py): where they have a hash whose
        # newest result is a pass, or are those from before the change
        newest = {}
        for _, machines, passed in said:
            newest.setdefault(machines, passed)
        out.append({**t, "same": [base] if base and not needs(files, VM_JOB) else [], "passed": [m for m, passed in newest.items() if passed]})
    return {"vm": json.dumps(out)}


def parts_of(names, folders):
    """What runs by itself: a test, or a part of one whose .nix lists `parts`"""
    out = []
    for name in names:
        text = ""
        with contextlib.suppress(OSError, KeyError), open(os.path.join(ROOT, f"tests/{folders[name]}/{name}.nix")) as f:
            text = f.read()
        parts = re.search(r"(?m)^  parts = \[([^\]]*)\];", text)
        out += [{"name": f"{name} ({p})" if p else name, "check": name, "part": p} for p in (re.findall(r'"([\w-]+)"', parts[1]) if parts else [""])]
    return out


def plan(workflow, base, head, event="workflow_dispatch", ref="refs/heads/queue/1", only=""):
    if base and not COMMIT.fullmatch(base):
        sys.exit(f"::error::base must be a full commit id, not {base}")
    main = ref == "refs/heads/main"
    mode = "cache" if main and (event != "workflow_dispatch" or base) and not only else "test"
    if base and mode == "test" and between(base, head) is None:
        sys.exit(f"::error::no commit {base} to compare with")
    if workflow == "app":
        out = app(base, head, mode, event, only)
    elif mode == "cache":
        out = {job.replace("-", "_"): True for job in JOBS[workflow]}
    else:
        out = vm(base, head) if workflow == "vm" else whole(workflow, base, head)
    return {"mode": mode, **{k: str(v).lower() if isinstance(v, bool) else v for k, v in out.items()}}


def main():
    env = os.environ
    base, head = env.get("BASE", ""), env["GITHUB_SHA"]
    if sys.argv[1] == "steps":
        out = {k: str(v).lower() for k, v in steps(base, head).items()}
    else:
        out = plan(sys.argv[1], base, head, env["GITHUB_EVENT_NAME"], env["GITHUB_REF"], env.get("ONLY", "") if sys.argv[1] == "app" else "")
    lines = "".join(f"{k}={v}\n" for k, v in out.items())
    print(lines, end="")
    with open(env["GITHUB_OUTPUT"], "a") as f:
        f.write(lines)


if __name__ == "__main__":
    main()
