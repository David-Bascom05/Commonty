#!/usr/bin/env python3
# What deletes for good: every function in the Rust that ships that deletes a
# stored file, a version of one, or a file or folder of a disk.
#   deletes.py   print them, file by file
# What each deletes and what must be known first: .github/tests/test_deletes.py
import re

import unread

CALL = re.compile(
    r"(?:\.\s*|\b\w+::|(?<![\w.:]))(?:delete|delete_version|delete_multiple|purge|erase|remove_file|remove_dir|remove_dir_all|unlink|unlinkat|lfs_delete)\s*\("
    # the same handed on by name
    r"|\b(?:fs|nofollow)::remove_(?:file|dir|dir_all)\b"
    # a build's sealed files in storage
    r"|\bobjects::remove\s*\("
    # the wrappers with a name of their own
    r"|\b(?:collect_object|delete_catalog|delete_key|delete_repository|drop_stripe|drop_strays|erase_space|forget_account|remove_private)\s*\("
    # a storage folder's file, a server's saved worlds, a kept version on a box
    r"|(?<![\w.:])remove\s*\(\s*root\b"
    r"|\b(?:dir|saves)\s*\.\s*remove\s*\("
    # a service's rows, a database's rows, a disk's snapshot
    # a key in Android's Keystore, called by name
    r"|\"deleteEntry\""
    r"|\.\s*delete\s*\.\s*(?:push|extend|insert)\s*\(|\bDELETE FROM |\"destroy\""
)
# what only tests and the app's own walks through itself run
TRIES = re.compile(r"/(?:testing|careless|agenttest|backupstest|doortest|livecheck|walk\w*)\.rs$|/e2e_\w+/|/build\.rs$")
FN = re.compile(r"\bfn\s+(\w+)")


def found(text):
    """The functions of a file that delete, sorted; a call in none is "" """
    text = unread.ships(text)
    fns = []
    for m in FN.finditer(text):
        brace, semi = text.find("{", m.end()), text.find(";", m.end())
        if brace < 0 or 0 <= semi < brace and "[" not in text[m.end():semi]:
            continue
        fns.append((m.start(), unread.closes(text, brace), m[1]))
    out = set()
    for m in CALL.finditer(text):
        if re.search(r"\bfn\s+$", text[max(0, m.start() - 8):m.start()]):
            continue
        inside = [f for f in fns if f[0] < m.start() < f[1]]
        out.add(max(inside)[2] if inside else "")
    return sorted(out)


def now(root=unread.ROOT):
    """{file: its functions that delete}, of core/ and app/"""
    return {f: fns for f, fns in unread.each(found, root).items() if not TRIES.search(f)}


if __name__ == "__main__":
    for name, fns in now().items():
        print(f"{name}: {', '.join(fns)}")
