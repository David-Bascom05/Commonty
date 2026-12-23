#!/usr/bin/env python3
# The wall between core and the apps (docs/design/layers.md): the layer of
# every workspace crate, and the dependencies that break the rule. A layer
# uses only what is below it, and one app never uses another.
# Tests, with the list of what is still wrong: .github/tests/test_layers.py
#   layers.py   print the dependencies that break the rule now
import units

RULES = "rules"    # core's pure decisions, the ones proofs/code proves
CORE = "core"      # what boxes and Workers stand on: storage, accounts, transport, updates, control
DEVICE = "device"  # the app's own core: its key, sign-in, lock, sync, updates, what programs may ask
SHELL = "shell"    # what puts the apps together
TESTS = "tests"    # test fleets: they use anything, and only tests use them
# any other layer is an app, by its name
ORDER = {RULES: 0, CORE: 1, DEVICE: 2, SHELL: 4}
APP = 3

# folder -> layer; the longest one that holds the crate counts. A folder of
# core/ that is not here has no layer: say which when adding one
LAYERS = {
    "core/storage/core": RULES,
    "core/accounts/core": RULES,
    "core/accounts/guests": RULES,
    "core/control/core": RULES,
    "core/compute/core": RULES,
    "core/updates/core": RULES,
    "core/storage": CORE,
    "core/accounts": CORE,
    "core/transport": CORE,
    "core/feed": CORE,
    # what each service may say of itself (docs/design/uptime.md)
    "core/status": CORE,
    "core/network": CORE,
    "core/control": CORE,
    "core/compute": CORE,
    "core/updates": CORE,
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
    "app/tauri": SHELL,
    # every app's Monty tools, put together for the window
    "core/monty/all": SHELL,
    "core/accounts/mailtest": TESTS,
    "core/ci/testing": TESTS,
    "core/git/testing": TESTS,
    "core/network/testing": TESTS,
    "core/transport/testing": TESTS,
    "tests/monty": TESTS,
    "core/ci": "ci",
    "core/drive": "files",
    "core/games": "games",
    "core/git": "git",
    "core/mail": "mail",
    "core/monty": "monty",
    "core/movies": "movies",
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


if __name__ == "__main__":
    for a, b, kind in now():
        print(f"{a} -> {b} ({kind})")
