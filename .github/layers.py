#!/usr/bin/env python3
# The wall between core and the apps (docs/design/layers.md): the layer of
# every workspace crate, and the dependencies that break the rule. A layer
# uses only what is below it, and one app never uses another.
# And how an app starts work of its own: only for a sitting, by the device's
# `behind` (app/device/src/sitting.rs), so that a lock ends it.
# And the same for the window's pages (app/web): what each file loads.
# Tests, with the lists of what is still wrong or rightly so: .github/tests/test_layers.py
#   layers.py   print the dependencies and the loads that break the rule now
import os
import re

import units

RULES = "rules"    # core's pure decisions, the ones proofs/code proves
CORE = "core"      # what boxes and Workers stand on: storage, accounts, transport, updates, control
DEVICE = "device"  # the app's own core: its key, sign-in, lock, sync, updates, what programs may ask
SHARED = "shared"  # what two or more apps use, and which knows none of them: app/shared
SHELL = "shell"    # what puts the apps together
TESTS = "tests"    # test fleets: they use anything, and only tests use them
# any other layer is an app, by its name
ORDER = {RULES: 0, CORE: 1, DEVICE: 2, SHARED: 3, SHELL: 5}
APP = 4

# folder -> layer; the longest one that holds the crate counts. A folder of
# core/ that is not here has no layer: say which when adding one
LAYERS = {
    "core/storage/core": RULES,
    "core/accounts/core": RULES,
    "core/accounts/guests": RULES,
    "core/control/core": RULES,
    # what CI may do, the controller's rule for its sign-in tokens too
    "core/ci/core": RULES,
    "core/compute/core": RULES,
    "core/updates/core": RULES,
    # whether this machine is on its battery: one rule, read from /sys
    "core/power": RULES,
    "core/storage": CORE,
    "core/accounts": CORE,
    "core/transport": CORE,
    "core/feed": CORE,
    # S3 and public sites over a store: the app serves them here, a box there
    "core/buckets": CORE,
    "core/network": CORE,
    "core/control": CORE,
    "core/compute": CORE,
    "core/updates": CORE,
    "core/held": CORE,
    "core/loopback": CORE,
    "core/cli": CORE,
    "core/vmm": CORE,
    # what every app's Monty tools are written against
    "core/monty/api": CORE,
    "app/core": DEVICE,
    "app/device": DEVICE,
    "app/keystore": DEVICE,
    "app/authn": DEVICE,
    "app/agent": DEVICE,
    "app/updater": DEVICE,
    "app/org": DEVICE,
    "app/shared": SHARED,
    "app/tauri": SHELL,
    # the box's program for computers, with the games on them
    "core/compute/program": SHELL,
    # every app's Monty tools, put together for the window
    "core/monty/all": SHELL,
    "core/accounts/mailtest": TESTS,
    "core/accounts/testing": TESTS,
    "core/ci/testing": TESTS,
    "core/git/testing": TESTS,
    "core/network/testing": TESTS,
    "core/transport/testing": TESTS,
    "tests/monty": TESTS,
    "core/ci": "git",  # Git and its CI are one app
    "core/drive": "files",
    "core/games": "games",
    "core/git": "git",
    "core/mail": "mail",
    "core/monty": "monty",
    "core/movies": "movies",
    "core/music": "music",
    "core/pages": "pages",
    "core/passwords": "passwords",
    "core/photos": "photos",
    "core/projects": "projects",
}


def layer(d):
    """The layer of the crate in folder d, None when nobody said. A folder of
    app/ that is none of the device's own is the app of its name"""
    held = [p for p in LAYERS if units.matches(d, p)]
    if held:
        return LAYERS[max(held, key=len)]
    top, _, rest = d.partition("/")
    return rest.split("/")[0] if top == "app" and rest else None


def allowed(a, b):
    """Whether what ships of layer a may use layer b"""
    if a == TESTS:
        return True
    if b == TESTS:
        return False
    return a == b or ORDER.get(a, APP) > ORDER.get(b, APP)


def wrong(ships, tests, layer_of=layer):
    """[(crate, the crate it must not use, "ships" or "tests")], sorted.
    ships: {crate: what it builds and runs with}; tests: {crate: what only its
    tests use}. A test may use a test fleet"""
    out = []
    for kind, deps in (("ships", ships), ("tests", tests)):
        for a, ds in deps.items():
            for b in ds:
                la, lb = layer_of(a), layer_of(b)
                if not allowed(la, lb) and not (kind == "tests" and lb == TESTS):
                    out.append((a, b, kind))
    return sorted(out)


def now():
    """The dependencies that break the rule in this tree"""
    _, ships = units.graph(("dependencies", "build-dependencies"))
    _, every = units.graph()
    return wrong(ships, {d: every[d] - ships[d] for d in every})


WINDOW = "app/tauri"
# crates of core that run in the window's process with a person's pictures and
# films, moved there from Photos and Movies: looked at as those are
WATCHED = ("core/storage/ffmpeg", "core/storage/media")
# every way a thread, or a task that outlives its caller, is started
# (thread::scope ends with its caller)
STARTS = re.compile(r"thread::spawn\b|thread::Builder\b|\bspawn_blocking\b|async_runtime::spawn\b|tokio::spawn\b|task::spawn\b"
                    r"|\brt\.spawn\b|\bhandle\.spawn\b|rayon::spawn\b|\buse std::thread::(?:spawn|\{[^}]*\bspawn\b)")


def shipped(text):
    """Rust source without its comments and its `#[cfg(test)]` modules"""
    out, lines, i = [], text.split("\n"), 0
    while i < len(lines):
        if re.match(r"\s*#\[cfg\((all\()?test\b", lines[i]) and i + 1 < len(lines) and re.match(r"\s*(pub(\(\w+\))? )?mod \w+ \{", lines[i + 1]):
            indent = len(lines[i]) - len(lines[i].lstrip())
            i += 2
            while i < len(lines) and lines[i] != " " * indent + "}":
                i += 1
        else:
            out.append(re.sub(r"(^|\s)//.*", "", lines[i]))
        i += 1
    return "\n".join(out)


# memory that outlives its caller: a static that can change after it was made.
# Atomics hold a number or a flag, never a person's things
STATICS = re.compile(r"(?<!')\bstatic\s+(?:mut\s+)?(\w+)\s*:(?!:)\s*([^=;]+?)\s*=")
CHANGES = re.compile(r"\b(?:Mutex|RwLock|RefCell|Cell|UnsafeCell|OnceLock|OnceCell|LazyLock|LazyCell|Held)\b")


def statics(text):
    """The statics in `text` that can hold something, sorted"""
    return sorted(n for n, t in STATICS.findall(shipped(text)) if CHANGES.search(t))


def in_window(ships, layer_of=layer):
    """The apps' crates that run in the app's process, what they share, the window's, and WATCHED"""
    seen, todo = set(), [WINDOW]
    while todo:
        d = todo.pop()
        if d not in seen:
            seen.add(d)
            todo += ships.get(d, [])
    return sorted(d for d in seen if ORDER.get(layer_of(d), APP) >= ORDER[SHARED] or d in WATCHED)


def sources(see, root=units.ROOT, dirs=None):
    """{file: what `see` finds in it}, for `dirs` (what runs in the window's
    process), where it finds something"""
    if dirs is None:
        dirs = in_window(units.graph(("dependencies", "build-dependencies"))[1])
    out = {}
    for d in dirs:
        for top, _, files in os.walk(os.path.join(root, d, "src")):
            for f in files:
                if f.endswith(".rs"):
                    path = os.path.join(top, f)
                    with open(path, encoding="utf-8") as r:
                        found = see(r.read())
                    if found:
                        out[os.path.relpath(path, root)] = found
    return out


def starts(root=units.ROOT, dirs=None):
    """{file: how many threads or tasks it starts by itself}"""
    return sources(lambda text: len(STARTS.findall(shipped(text))), root, dirs)


def keeps(root=units.ROOT, dirs=None):
    """{file: its statics that can hold something}"""
    return sources(statics, root, dirs)


# The window's pages. From below: the kit (small controls), the shared parts
# (whole viewers), the apps (a folder of screens/ each), and the window, which
# puts them together and alone knows every app
WEB = "app/web"
KIT = "kit"
GIVEN = "given"  # the window's own that it gives every app: calls, words, the space
MATERIAL = "material"  # fonts and libraries, which load nothing of ours
GIVES = ("app.js", "apps.js", "space.js", "screens/monty-w9.js")
ONE_APP = {"images": "computers"}  # two folders of screens, one app (units.py, SCREENS)


def page_layer(f):
    """The layer of a file, by its path in app/web"""
    top, _, rest = f.partition("/")
    folder, _, inner = rest.partition("/")
    if top in ("vendor", "fonts", "licences"):
        return MATERIAL
    if top == "shared":
        return KIT if folder == "kit" and inner else SHARED
    if f in GIVES:
        return GIVEN
    return ONE_APP.get(folder, folder) if top == "screens" and inner else SHELL


def may_load(a, b):
    """Whether a file of page layer a may load one of layer b"""
    if a == b or b == MATERIAL or a in (SHELL, GIVEN):
        return True
    return b in {KIT: (), SHARED: (KIT,), MATERIAL: ()}.get(a, (KIT, SHARED, GIVEN))


# `import x from`, `export x from`, `import "x"`, `import("x")`, a worker's or a file's `new URL("x", import.meta.url)`
LOADS = re.compile(r"""(?:\bfrom|\bimport)\s*\(?\s*(["'])([./][^"'\n]*)\1|\bnew URL\(\s*(["'`])([^"'`\n]*)\3\s*,\s*import\.meta\.url""")
# one whose name is worked out as it runs, which no check can follow
UNREAD = re.compile(r"""\bimport\(\s*(?!["'\s])|\bnew URL\(\s*(?!["'`\s])[^()\n]*,\s*import\.meta\.url|\bimport\.meta\.resolve\b""")
STYLES = re.compile(r"""(?:@import\s+(?:url\(\s*)?|\burl\(\s*)["']?((?!data:|#)[^"')\s]+)""")
WORKED_OUT = "a name worked out as it runs"


def loads(f, text):
    """What the page file f loads, by its path in app/web"""
    if f.endswith(".css"):
        names, out = STYLES.findall(text), set()
    else:
        names = [a or b for _, a, _, b in LOADS.findall(text)]
        out = {WORKED_OUT} if UNREAD.search(text) or any("${" in n for n in names) else set()
    for n in names:
        path = n.split("?")[0].split("#")[0]
        out.add(os.path.normpath(path.lstrip("/") if path.startswith("/") else os.path.join(os.path.dirname(f), path)))
    return out


def page_wrong(files):
    """[(file, what it must not load)], sorted. files: {path in app/web: text}"""
    return sorted((f, to) for f, text in files.items() for to in loads(f, text)
                  if to == WORKED_OUT or not may_load(page_layer(f), page_layer(to)))


def page_files(root=units.ROOT):
    """The window's own scripts and styles: {path in app/web: text}"""
    out, web = {}, os.path.join(root, WEB)
    for top, dirs, files in os.walk(web):
        dirs[:] = [d for d in dirs if d != "vendor"]
        for f in files:
            if f.endswith((".js", ".mjs", ".css")):
                path = os.path.join(top, f)
                with open(path, encoding="utf-8") as r:
                    out[os.path.relpath(path, web).replace(os.sep, "/")] = r.read()
    return out


if __name__ == "__main__":
    for a, b in page_wrong(page_files()):
        print(f"{WEB}/{a} -> {b}")
    for a, b, kind in now():
        print(f"{a} -> {b} ({kind})")
