#!/usr/bin/env python3
"""The oldest macOS a built Commonty.app says it runs on, checked against the
one we support (docs/design/ci.md, macOS runners): Info.plist's
LSMinimumSystemVersion and every Mach-O in Contents/MacOS (its
LC_BUILD_VERSION minos, or LC_VERSION_MIN_MACOSX). A newer SDK or runner
image must never raise it unseen.

  minimum.py <Commonty.app> <plist> <binaries>
      exit 0 when Info.plist says <plist> and no binary asks for a macOS
      newer than <binaries> (arm64 cannot go below 11.0, so its binaries say
      11.0 where Info.plist says 10.13, as the released 0.12 does)
  minimum.py <Commonty.app>      print what each says
"""
import os
import plistlib
import struct
import sys

LC_BUILD_VERSION, LC_VERSION_MIN_MACOSX = 0x32, 0x24
PLATFORM_MACOS = 1


def version(v):
    return f"{v >> 16}.{(v >> 8) & 0xff}" + (f".{v & 0xff}" if v & 0xff else "")


def minos_of(data, off=0):
    """The macOS minimums of one Mach-O, or of each slice of a fat binary"""
    magic = struct.unpack_from(">I", data, off)[0]
    if magic in (0xCAFEBABE, 0xCAFEBABF):
        n = struct.unpack_from(">I", data, off + 4)[0]
        wide = magic == 0xCAFEBABF
        out = []
        for i in range(n):
            if wide:
                _, _, o, _, _, _ = struct.unpack_from(">iiQQII", data, off + 8 + i * 32)
            else:
                _, _, o, _, _ = struct.unpack_from(">iiIII", data, off + 8 + i * 20)
            out += minos_of(data, o)
        return out
    le = struct.unpack_from("<I", data, off)[0]
    if le not in (0xFEEDFACF, 0xFEEDFACE):
        raise ValueError("not a Mach-O")
    ncmds = struct.unpack_from("<I", data, off + 16)[0]
    p = off + (32 if le == 0xFEEDFACF else 28)
    out = []
    for _ in range(ncmds):
        cmd, size = struct.unpack_from("<II", data, p)
        if cmd == LC_BUILD_VERSION:
            platform, minos = struct.unpack_from("<II", data, p + 8)
            if platform == PLATFORM_MACOS:
                out.append(version(minos))
        elif cmd == LC_VERSION_MIN_MACOSX:
            out.append(version(struct.unpack_from("<I", data, p + 8)[0]))
        p += size
    return out


def said(app):
    with open(os.path.join(app, "Contents", "Info.plist"), "rb") as f:
        out = {"Info.plist": plistlib.load(f).get("LSMinimumSystemVersion")}
    folder = os.path.join(app, "Contents", "MacOS")
    for name in sorted(os.listdir(folder)):
        with open(os.path.join(folder, name), "rb") as f:
            got = sorted(set(minos_of(f.read())))
        out[name] = ",".join(got) or None
    return out


def key(v):
    return tuple(int(x) for x in v.split("."))


def wrong(got, plist, binaries):
    out = [] if got["Info.plist"] == plist else [f"Info.plist says {got['Info.plist']}, not {plist}"]
    for k, v in got.items():
        if k == "Info.plist":
            continue
        if not v:
            out.append(f"{k} says no macOS minimum")
        elif any(key(x) > key(binaries) for x in v.split(",")):
            out.append(f"{k} asks for macOS {v}, newer than {binaries}")
    return out


def main():
    got = said(sys.argv[1])
    for k, v in got.items():
        print(f"{k}: {v}")
    if len(sys.argv) > 3:
        bad = wrong(got, sys.argv[2], sys.argv[3])
        if bad:
            sys.exit("the oldest macOS this build runs on moved: " + "; ".join(bad))


if __name__ == "__main__":
    main()
