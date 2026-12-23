#!/usr/bin/env python3
# Which layer every workspace crate is in, and the dependencies that break
# the rule (docs/design/layers.md): core never depends on an app, and apps
# never depend on each other. Tests: .github/tests/test_layers.py
#   layers.py   print the dependencies that break it now
import os

import units

# lower never depends on higher
CORE = "core"      # what boxes and services stand on: keys, storage, transport, updates, control
DEVICE = "device"  # the app's own core: the key, sign-in, lock, sync, updates, shared spaces
SHELL = "shell"    # the window, which puts the apps together: nothing depends on it
TESTS = "tests"    # test fleets: may use anything, and only tests use them
# every other layer is an app, by its name

LAYERS = {
    CORE: ["core/accounts/core", "core/accounts/guests", "core/accounts/worker", "core/accounts/client",
           "core/accounts/keys", "core/storage/core", "core/storage/store", "core/storage/net",
           "core/transport", "core/feed", "core/network", "core/updates/core", "core/updates/provenance",
           "core/control/core", "core/control/worker", "core/control/agent", "core/compute/core",
           "core/compute/box", "core/ci/core", "core/ci/client", "core/ci/workflow", "core/ci/executor",
           "core/cli", "core/loopback"],
    DEVICE: ["app/core", "app/device", "app/keystore", "app/authn", "app/agent", "app/updater", "app/org"],
    SHELL: ["app/tauri"],
    TESTS: ["core/accounts/mailtest", "core/ci/testing", "core/git/testing", "core/network/testing",
            "core/transport/testing"],
    "mail": ["core/mail/core", "core/mail/seal", "core/mail/box", "app/mail"],
    "photos": ["core/photos/core", "core/photos/codecs", "core/photos/render", "core/photos/store",
               "core/photos/import", "app/photos"],
    "movies": ["core/movies/core", "core/movies/store", "core/movies/convert", "app/movies"],
    "pages": ["core/pages/core", "core/pages/engine"],
    "games": ["core/games/core", "core/games/mods", "core/games/runner", "app/games"],
    "git": ["core/git/core", "core/git/remote", "core/git/view", "core/git/box", "app/git"],
    "computers": ["app/computers"],
}
ORDER = {CORE: 0, DEVICE: 1, SHELL: 3}
APP = 2


def layer_of():
    return {d: layer for layer, dirs in LAYERS.items() for d in dirs}


def allowed(a, b):
    """Whether a crate of layer a may depend on one of layer b"""
    if a == TESTS:
        return b != SHELL
    if b == TESTS:
        return False
    if a == b:
        return True
    ra, rb = ORDER.get(a, APP), ORDER.get(b, APP)
    # two apps share a rank and reach each other only through core
    return ra > rb


def wrong(deps, shipped, layers):
    """[(crate, the crate it must not depend on)], sorted. deps is every
    dependency, shipped the ones outside tests: only a test may use a test
    fleet. A crate in no layer is test_layers.py's to refuse"""
    return sorted((a, b) for a, ds in deps.items() for b in ds
                  if a in layers and b in layers and not allowed(layers[a], layers[b])
                  and not (layers[b] == TESTS and b not in shipped[a]))


def now():
    """The dependencies that break the rule in this tree"""
    _, deps = units.graph()
    _, shipped = units.graph(("dependencies", "build-dependencies"))
    return wrong(deps, shipped, layer_of())


def main():
    for a, b in now():
        print(f"{a} -> {b}")


def main():
    _, deps = units.graph()
    for a, b in wrong(deps, layer_of()):
        print(f"{a} -> {b}")


if __name__ == "__main__":
    main()
