#!/usr/bin/env python3
# Units and their promises (docs/design/ci.md, Units and their promises):
# every workspace crate is a unit; its promises are its public API
# (api.txt, written by .github/api.py) and its contract tests
# (tests/contract*.rs). A pull request runs the tests of the units it
# touches, and the walk's sections of those units; when a unit's promises
# change, every unit that depends on it (the cargo graph, dev-dependencies
# included, followed all the way up) runs too. Otherwise dependents are
# skipped. Main runs everything on every push (changes.py).
#   units.py <base-rev> <head-rev>   print the plan, as JSON
# Tests: .github/tests/test_units.py
import json
import os
import subprocess
import sys
import tomllib

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))

# The walk's sections (app/tauri/src/walk.rs, SECTIONS); "shell" always walks
SECTIONS = ["shell", "mail", "photos", "movies", "files", "git", "settings", "games", "computers", "pages", "passwords", "org"]

# what each app crate's code is walked by. The device's settings and files
# screens are its own; app-core's commands are every screen's. The window's
# crate is every section when its own code changes, the shell alone when it
# runs only as a dependent
WALKED = {
    "commonty-app": ["shell"],
    "commonty-app-core": SECTIONS,
    "commonty-app-device": ["settings", "files"],
    "commonty-app-photos": ["photos"],
    "commonty-app-movies": ["movies"],
    "commonty-app-mail": ["mail"],
    "commonty-app-git": ["git"],
    "commonty-app-computers": ["computers"],
    "commonty-app-passwords": ["passwords"],
    "commonty-app-games": ["games"],
    "commonty-app-org": ["org"],
    "commonty-app-pages": ["pages"],
    # the viewer the apps share: every app that shows a PDF walks when it changes
    "commonty-shared-pdf": ["files", "pages", "mail"],
    "commonty-app-updater": ["shell"],
}

# the window's pages: a service's screens are its section's; the rest of
# the pages (app.js, the kit, styles, fonts) are every section's
SCREENS = {
    "app/web/screens/computers": ["computers"],
    "app/web/screens/images": ["computers"],
    "app/web/screens/files": ["files"],
    "app/web/screens/games": ["games"],
    "app/web/screens/git": ["git"],
    "app/web/screens/mail": ["mail"],
    "app/web/screens/movies": ["movies"],
    "app/web/screens/pages": ["pages"],
    "app/web/screens/photos": ["photos"],
    "app/web/screens/settings/org.js": ["org"],
    "app/web/screens/settings/org.css": ["org"],
    "app/web/screens/settings/movies.js": ["settings", "movies"],
    "app/web/screens/settings/pages.js": ["settings", "pages"],
    "app/web/screens/settings": ["settings"],
    "app/web/screens/signin": ["shell"],
    "app/web/screens/home.js": ["shell"],
    "app/web/screens/home.css": ["shell"],
    "app/web/screens/arrange.js": ["shell"],
    # what the apps share (app/web/shared/<name>): walked with every app that shows it
    "app/web/shared/pdf": ["files", "pages", "mail"],
}
PAGES = ["app/web", "app/isolation"]

# the walk's own files: its fixtures of one service, else every section
WALK_FILES = {
    "app/tauri/src/walk_movies.rs": ["movies"],
    "app/tauri/src/walk_games.rs": ["games"],
    "app/tauri/src/walk_pages.rs": ["pages"],
    "app/tauri/src/walk_computers.rs": ["computers"],
    "app/tauri/src/walk_org.rs": ["org"],
}
WALK_ALL = ["app/tauri/src/walk.rs", "app/tauri/src/walk_layout.js", "app/check-native-ui.sh",
            "tests/photos/samples.sh", "tests/movies/walk-film.sh"]

# files outside a crate that crates read: the units they touch
READ_BY = {
    "fleet/fleet.json": ["app/device", "app/photos", "app/updater", "app/tauri"],
    "workers/mail": ["app/mail"],
    "app/tauri/tauri.conf.json": ["app/updater"],
    # the app's version (the device's and the updater's build scripts)
    "app/tauri/Cargo.toml": ["app/device", "app/updater"],
}

# a change here may change what every unit builds or how CI runs them
EVERYTHING = ["Cargo.toml", "Cargo.lock", ".github/changes.py", ".github/units.py", ".github/api.py",
              ".github/workflows/app.yml", ".github/tests", "rust-toolchain.toml"]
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
    """What a change runs. files None: everything (main, tags, an unknown range)"""
    dirs = sorted(deps)
    if files is None or any(matches(f, p) for f in files for p in EVERYTHING):
        return {"all": True, "units": sorted(names[d] for d in dirs), "touched": [], "promised": [],
                "sections": list(SECTIONS), "walk": True}
    files = [f for f in files if not any(matches(f, p) for p in NOTHING)]
    touched, promised, sections = set(), set(), set()
    for f in files:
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
        "sections": [s for s in SECTIONS if s in sections],
        "walk": walk,
        "every_section": every,
    }


def changed(base, head):
    if not base or set(base) == {"0"}:
        return None
    r = subprocess.run(["git", "diff", "--name-only", "--no-renames", f"{base}...{head}"],
                       capture_output=True, text=True, cwd=ROOT)
    if r.returncode != 0:
        return None
    return [line for line in r.stdout.splitlines() if line]


def main():
    base, head = sys.argv[1], sys.argv[2]
    names, deps = graph()
    print(json.dumps(plan(changed(base, head), names, deps), indent=1))


if __name__ == "__main__":
    main()
