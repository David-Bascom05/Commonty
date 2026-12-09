#!/usr/bin/env python3
# The finished Windows image must hold the product key nowhere: reads the
# whole file system as a tar stream on stdin (guestfish tar-out, registry
# hives included) and looks for the key as text, UTF-16 and with and
# without its dashes. Names the files it is in, never the key itself.
# Executables (PE files) are left out: Windows' own binaries carry
# Microsoft's published generic keys (the tests' dummy key is one), and
# nothing writes a product key into a program.
#   scan.py <file holding the key> < image.tar
import sys
import tarfile

key = open(sys.argv[1]).read().strip()
plain = [key, key.replace("-", "")]
needles = [s.encode() for s in plain] + [s.encode("utf-16-le") for s in plain]
needles += [n.lower() for n in needles]
keep = max(len(n) for n in needles)
found = []
with tarfile.open(fileobj=sys.stdin.buffer, mode="r|") as tar:
    for member in tar:
        if not member.isfile():
            continue
        f = tar.extractfile(member)
        tail = b""
        first = True
        while True:
            chunk = f.read(1 << 22)
            if not chunk:
                break
            if first and chunk[:2] == b"MZ":
                break
            first = False
            window = tail + chunk
            if any(n in window for n in needles):
                found.append(member.name)
                break
            tail = window[-keep:]
for name in found:
    print("the product key is in", name)
sys.exit(1 if found else 0)
