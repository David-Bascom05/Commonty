#!/usr/bin/env python3
# Units and their promises (docs/design/ci.md, Units and their promises):
# every workspace crate is a unit; its promises are its public API
# (api.txt, written by .github/api.py) and its contract tests
# (tests/contract*.rs). A pull request runs the tests of the units it
# touches, and the walk's sections of those units; when a unit's promises
# change, every unit that depends on it (the cargo graph, dev-dependencies
# included, followed all the way up) runs too. Otherwise dependents are
# skipped, and run in the release's run (changes.py).
# Tests: .github/tests/test_units.py
import os
import re
import tomllib

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))

# The walk's sections are its files (app/tauri/src/walk/<section>.rs), in the
# order it walks them; "shell" always walks. A new one is found by itself, with
# the crate, the screens and the made-up answers of its name; what is another
# section's as well is listed below
WALK = "app/tauri/src/walk"


def walk_files():
    """{section: its file's text}, in the walk's order"""
    out = {}
    for f in os.listdir(os.path.join(ROOT, WALK)):
        if f.endswith(".rs"):
            with open(os.path.join(ROOT, WALK, f), encoding="utf-8") as t:
                out[f[:-3]] = t.read()
    return dict(sorted(out.items(), key=lambda kv: (int(re.search(r"\bdesktop: &\[\((\d+)", kv[1])[1]), kv[0])))


WALKS = walk_files()
SECTIONS = list(WALKS)


def named(pattern):
    """{path: [section]} of what bears a section's name"""
    return {pattern.format(s): [s] for s in SECTIONS if os.path.exists(os.path.join(ROOT, pattern.format(s)))}


# what each app crate's code is walked by. The device's settings and files
# screens are its own; app-core's commands are every screen's. The window's
# crate is every section when its own code changes, the shell alone when it
# runs only as a dependent
WALKED = {f"commonty-app-{s}": [s] for s in SECTIONS if os.path.exists(os.path.join(ROOT, "app", s, "Cargo.toml"))} | {
    "commonty-app": ["shell"],
    "commonty-app-core": SECTIONS,
    "commonty-app-device": ["settings", "files"],
    # the viewer the apps share: every app that shows a PDF walks when it changes
    "commonty-shared-pdf": ["files", "pages", "mail"],
    "commonty-app-updater": ["shell"],
}

# the window's pages: a service's screens are its section's; the rest of
# the pages (app.js, the kit, styles, fonts) are every section's
SCREENS = named("app/web/screens/{}") | {
    "app/web/screens/images": ["computers"],
    "app/web/screens/settings/org.js": ["org"],
    "app/web/screens/settings/org.css": ["org"],
    "app/web/screens/settings/projects.js": ["settings", "projects"],
    "app/web/screens/signin": ["shell"],
    "app/web/screens/home.js": ["shell"],
    "app/web/screens/home.css": ["shell"],
    "app/web/kit/arrange.js": ["shell", "files", "pages", "mail"],
    # what the apps share (app/web/shared/<name>): walked with every app that shows it
    "app/web/shared/pdf": ["files", "pages", "mail"],
}
# shared by some services' screens alone, and what About shows (test_units.py)
SCREENS |= {"app/web/shared/preview": ["git", "mail"], "app/web/shared/photo": ["photos"],
            "app/web/licences": ["settings"], "app/web/whatsnew.txt": ["settings"]}
PAGES = ["app/web", "app/isolation"]

# the walk's own files: a section's steps and its made-up answers are that
# section's; the shell's, which every walk starts with, are every section's
WALK_FILES = named("app/tauri/src/walk_{}.rs") | {
    # organisations' steps start from Settings
    "app/tauri/src/walk/settings.rs": ["settings", "org"],
    "app/tauri/src/walk_pdf.rs": ["files"],
    "app/tauri/src/walk_ssh.rs": ["computers"],
}
WALK_FILES = {k: v for k, v in named(WALK + "/{}.rs").items() if v != ["shell"]} | WALK_FILES
WALK_ALL = ["app/tauri/src/walk.rs", WALK + "/shell.rs", "app/tauri/src/walk_layout.js", "app/tauri/src/walk_look.js",
            "app/check-native-ui.sh",
            "tests/photos/samples.sh", "tests/movies/walk-film.sh"]

# files outside a crate that crates read: the units they touch
READ_BY = {
    "fleet/fleet.json": ["app/device", "app/photos", "app/updater", "app/tauri"],
    "workers/mail": ["app/mail"],
    "app/tauri/tauri.conf.json": ["app/updater"],
    # the app's version (the device's and the updater's build scripts)
    "app/tauri/Cargo.toml": ["app/device", "app/updater"],
}

# files outside a crate whose change starts that crate's tests, but not its
# walk: app/core's page audits (tests/config.rs) read the window's pages
TESTS_READ = {"app/web": ["app/core"], "app/isolation": ["app/core"]}

# what else a unit's tests read, for whether an earlier pass still stands
# (reads, below); a change here alone does not start them in the queue
ALSO_READ = {
    "core/monty/docs": ["docs"],
    "core/monty/w5": ["app/web"],
    "core/monty/w8": ["tests/monty"],
    "core/monty/w9": ["app/web", "app/tauri/tauri.conf.json"],
    "core/accounts/mailtest": ["workers/mail"],
    "app/core": ["app/web"],
    "app/tauri": ["app"],
    "core/cli": ["tests/updates/sim", "os/base"],
}
# a change here may change what every unit builds or how its tests are run
EVERYTHING = ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".github/workflows/app.yml",
              ".github/app-build.sh", ".github/test-run.py"]
# notes and files no unit builds from
NOTHING = ["*.md"]


def matches(f, p):
    if p.startswith("*"):
        return f.endswith(p[1:])
    return f == p or f.startswith(p.rstrip("/") + "/")


def load(path):
    with open(os.path.join(ROOT, path, "Cargo.toml"), "rb") as f:
        return tomllib.load(f)


KINDS = ("dependencies", "dev-dependencies", "build-dependencies")


def graph(kinds=KINDS):
    """{dir: name}, {dir: set of dirs it depends on (dev and build too, unless kinds says)}"""
    with open(os.path.join(ROOT, "Cargo.toml"), "rb") as f:
        ws = tomllib.load(f)["workspace"]
    dirs = ws["members"]
    shared = {k: v for k, v in ws.get("dependencies", {}).items() if isinstance(v, dict) and "path" in v}
    names, deps = {}, {}
    for d in dirs:
        t = load(d)
        names[d] = t["package"]["name"]
        tables = [t.get(k, {}) for k in kinds]
        for tgt in t.get("target", {}).values():
            tables += [tgt.get(k, {}) for k in kinds]
        out = set()
        for table in tables:
            for key, spec in table.items():
                if not isinstance(spec, dict):
                    continue
                if "path" in spec:
                    p = os.path.normpath(os.path.join(d, spec["path"]))
                    if p != d:
                        out.add(p)
                elif spec.get("workspace") and key in shared:
                    out.add(os.path.normpath(shared[key]["path"]))
        deps[d] = {x for x in out if x in dirs}
    return names, deps


def dependents(deps):
    rev = {d: set() for d in deps}
    for d, ds in deps.items():
        for x in ds:
            rev.setdefault(x, set()).add(d)
    return rev


def up(start, rev):
    seen, todo = set(), list(start)
    while todo:
        d = todo.pop()
        for x in rev.get(d, ()):
            if x not in seen:
                seen.add(x)
                todo.append(x)
    return seen


def reads(d, deps):
    """Every path unit d's tests are built from or read"""
    all_of, todo = set(), [d]
    while todo:
        x = todo.pop()
        if x not in all_of:
            all_of.add(x)
            todo += deps.get(x, ())
    more = [p for x in all_of for p in ALSO_READ.get(x, [])]
    more += [p for p, ds in READ_BY.items() if all_of & set(ds)]
    more += [p for p, ds in TESTS_READ.items() if all_of & set(ds)]
    return sorted(all_of) + more + EVERYTHING


def unit_of(f, dirs):
    best = None
    for d in dirs:
        if matches(f, d) and (best is None or len(d) > len(best)):
            best = d
    return best


def promise(f, d):
    """Whether a changed file of unit d is one of its promises: its API, its
    contract tests, or what decides what dependents get (its manifest, its
    build script)"""
    rel = f[len(d) + 1:]
    return rel in ("api.txt", "Cargo.toml", "build.rs") or (rel.startswith("tests/contract") and rel.endswith(".rs"))


def plan(files, names, deps):
    """What a change runs. files None: everything (main, tags, an unknown range)."""
    dirs = sorted(deps)
    if files is None or any(matches(f, p) for f in files for p in EVERYTHING):
        return {"all": True, "units": sorted(names[d] for d in dirs), "touched": [], "promised": [], "audits": [],
                "sections": list(SECTIONS), "walk": True}
    files = [f for f in files if not any(matches(f, p) for p in NOTHING)]
    touched, promised, sections, tested = set(), set(), set(), set()
    for f in files:
        for p, ds in TESTS_READ.items():
            if matches(f, p):
                tested.update(x for x in ds if x in deps)
        for p, ds in READ_BY.items():
            if matches(f, p):
                touched.update(x for x in ds if x in deps)
        d = unit_of(f, dirs)
        if d is not None:
            touched.add(d)
            if promise(f, d):
                promised.add(d)
    rev = dependents(deps)
    run = touched | up(promised, rev)
    for d in run:
        sections.update(WALKED.get(names[d], []))
    # started only for their audits of what they read: apart, so they never
    # stand in for the units a change touches (changes.py's desktop fallback)
    audits = tested - run
    run |= tested
    # the window's own code, beyond the walk's fixtures: every section
    for f in files:
        if matches(f, "app/tauri") and f not in WALK_FILES and f not in WALK_ALL:
            sections.update(SECTIONS)
        hit = next((v for k, v in sorted(SCREENS.items(), key=lambda kv: -len(kv[0])) if matches(f, k)), None)
        if hit is not None:
            sections.update(hit)
        elif any(matches(f, p) for p in PAGES):
            sections.update(SECTIONS)
        if f in WALK_FILES:
            sections.update(WALK_FILES[f])
        if f in WALK_ALL:
            sections.update(SECTIONS)
    walk = bool(sections)
    if walk:
        sections.add("shell")
    every = set(SECTIONS) <= sections
    return {
        "all": False,
        "units": sorted(names[d] for d in run),
        "touched": sorted(names[d] for d in touched),
        "promised": sorted(names[d] for d in promised),
        "audits": sorted(names[d] for d in audits),
        "sections": [s for s in SECTIONS if s in sections],
        "walk": walk,
        "every_section": every,
    }


# The walk over up to SHARDS machines side by side: seconds each section took
# in one whole walk, to share them out evenly; only the balance depends on these
SHARDS = 5
# `//! Seconds:` in the section's file; one that does not say counts as a middling one
UNMEASURED = 200
SECONDS = {s: int(m[1]) if (m := re.search(r"(?m)^//! Seconds: (\d+)$", t)) else UNMEASURED for s, t in WALKS.items() if s != "shell"}
# the tests beside the walk, on the first machine: the window that comes back
# and the locked app (42), Developer settings (173), hostile mail (86)
AGENT = 301
# organisations' steps start from Settings (walk.rs, NEEDS)
TOGETHER = {"org": "settings"}


def shards(sections, n=SHARDS):
    """The walk job's matrix: every section on one machine, the shell on each"""
    groups = {}
    for s in SECONDS:
        if s in sections:
            groups.setdefault(TOGETHER.get(s, s), []).append(s)
    bins = [[AGENT if i == 0 else 0, []] for i in range(n)]
    for group in sorted(groups.values(), key=lambda g: (-sum(SECONDS[s] for s in g), g[0])):
        least = min(bins, key=lambda b: b[0])
        least[0] += sum(SECONDS[s] for s in group)
        least[1] += group
    used = [b[1] for b in bins if b[1]] or ([["shell"]] if sections else [])
    # the agent, locked-app and mail-frame tests run on the first
    return [{"shard": i + 1, "sections": ",".join(s), "agent": i == 0} for i, s in enumerate(used)]
