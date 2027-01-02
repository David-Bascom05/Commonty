#!/usr/bin/env python3
# The wall between core and the apps (docs/design/layers.md): the layer of
# every workspace crate, and the dependencies that break the rule. A layer
# uses only what is below it, and one app never uses another.
# And how an app starts work of its own: only for a sitting, by the device's
# `behind` (app/device/src/sitting.rs), so that a lock ends it.
# And how an app writes: through the device's saves (app/device/src/saves.rs).
# Tests, with the lists of what is still wrong or rightly so: .github/tests/test_layers.py
#   layers.py   print the dependencies that break the rule now
import os
import re

import units

RULES = "rules"    # core's pure decisions, the ones proofs/code proves
CORE = "core"      # what boxes and Workers stand on: storage, accounts, transport, updates, control
DEVICE = "device"  # the app's own core: its key, sign-in, lock, sync, updates, what programs may ask
SHARED = "shared"  # what apps use together and none owns (a viewer): app/shared/<name>, app/web/shared/<name>. It uses core and the kit, knows no app and no device
SHELL = "shell"    # what puts the apps together
TESTS = "tests"    # test fleets: they use anything, and only tests use them
# any other layer is an app, by its name
ORDER = {RULES: 0, CORE: 1, SHARED: 2, DEVICE: 3, SHELL: 5}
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
    "core/records/rules": RULES,
    # whether this machine is on its battery: one rule, read from /sys
    "core/power": RULES,
    "core/storage": CORE,
    "core/accounts": CORE,
    "core/transport": CORE,
    "core/feed": CORE,
    # friends: who said yes to whom, and what travels between them
    "core/people": CORE,
    # S3 and public sites over a store: the app serves them here, a box there
    "core/buckets": CORE,
    "core/network": CORE,
    "core/control": CORE,
    "core/compute": CORE,
    "core/updates": CORE,
    "core/held": CORE,
    # what a STEP file looks like, for the viewers of every app that holds files
    "core/shapes": CORE,
    "core/records": CORE,
    "core/loopback": CORE,
    # other people's websites, asked only at public addresses
    "core/web": CORE,
    # reads and draws PDFs for Pages, Files and Mail alike (docs/design/pdf.md): it uses nothing of the apps
    "core/pdf": CORE,
    # the fonts of everything people make, for every app (docs/design/app.md, Fonts)
    "core/fonts": CORE,
    # the words in a file, for every app's search (docs/design/search.md)
    "core/words": CORE,
    "core/looks": CORE,
    # Excel's files changed cell by cell (docs/design/sheets-edit.md)
    "core/sheets": CORE,
    "core/cli": CORE,
    "core/translate": CORE,
    "core/vmm": CORE,
    # the model runtime and the engine: Dictation and AI stand on them, and boxes will
    "core/ai": CORE,
    # what every app's Monty tools are written against
    "core/monty/api": CORE,
    # a viewer the apps share (docs/design/pdf.md, The viewer's door): below the apps, above core, never back
    "app/shared": SHARED,
    "app/core": DEVICE,
    "app/device": DEVICE,
    "app/keystore": DEVICE,
    "app/authn": DEVICE,
    "app/agent": DEVICE,
    "app/updater": DEVICE,
    # a text in, its translation out, for every app (docs/design/translator-app.md)
    "app/translation": DEVICE,
    # a picture in, its lines of text out, for every app (docs/design/photos-text.md)
    "app/reading": DEVICE,
    "app/org": DEVICE,
    # what looks at pictures, for every app that has some (docs/design/photos-search.md)
    "app/looks": DEVICE,
    "app/tauri": SHELL,
    # the box's program for computers, with the games on them
    "core/compute/program": SHELL,
    # every app's Monty tools, put together for the window
    "core/monty/all": SHELL,
    "core/accounts/mailtest": TESTS,
    "core/accounts/testing": TESTS,
    "core/backup/testing": TESTS,
    "core/ci/testing": TESTS,
    "core/git/testing": TESTS,
    "core/network/testing": TESTS,
    "core/transport/testing": TESTS,
    "tests/monty": TESTS,
    # the model runtime and the engine: Dictation and AI stand on them, and boxes will
    "core/ai": CORE,
    "core/ci": "git",  # Git and its CI are one app
    "core/drive": "files",
    "core/calendar": "calendar",
    "core/contacts": "contacts",
    "core/games": "games",
    "core/git": "git",
    "core/mail": "mail",
    "core/monty": "monty",
    "core/movies": "movies",
    "core/music": "music",
    "core/pages": "pages",
    "core/passwords": "passwords",
    "core/backup": "backup",
    "core/photos": "photos",
    "core/projects": "projects",
    "core/voice": "dictation",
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
# crates that run in the window's process with a person's pictures and films,
# moved from Photos and Movies to where apps share them: looked at as those are
WATCHED = ("core/storage/ffmpeg", "core/storage/media", "app/shared/cast")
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


# every way a file is written, by std or by storage's helpers for a file of
# the caller's own choosing
FILES = re.compile(r"\bfs::(?:write|copy|rename|hard_link)\b|\bFile::(?:create|create_new|options)\b|\bOpenOptions\b"
                   r"|\batomic_write\w*\(|\breplace_file\(|\bwrite_twice\(|\bkept::write\(|\bNamedTempFile\b"
                   r"|\buse (?:std|tokio)::fs::(?:write|copy|rename|hard_link|\{[^}]*\b(?:write|copy|rename|hard_link)\b)")
# every way an app gets the account's storage to write to, or writes past the
# device's saves
CLIENT = re.compile(r"\.with_client_(?:mut|mut_bg|lent|waiting|away|away_soon)\b|\.with_shared(?:_device|_client|_waiting)?\(|\.save_file\(|\.take(?:_new)?_file\(|\bsave_locked\(")


def in_window(ships, layer_of=layer):
    """The apps' crates that run in the app's process, the window's, and WATCHED"""
    seen, todo = set(), [WINDOW]
    while todo:
        d = todo.pop()
        if d not in seen:
            seen.add(d)
            todo += ships.get(d, [])
    return sorted(d for d in seen if ORDER.get(layer_of(d), APP) >= APP or d in WATCHED)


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


def writes(root=units.ROOT, dirs=None):
    """{file: (places that write a file, places that take storage to write to)}"""
    def see(text):
        text = shipped(text)
        n = len(FILES.findall(text)), len(CLIENT.findall(text))
        return n if any(n) else None
    return sources(see, root, dirs)


if __name__ == "__main__":
    for a, b, kind in now():
        print(f"{a} -> {b} ({kind})")
