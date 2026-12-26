#!/usr/bin/env python3
"""No icon but the ones generate.py makes, and Tauri's default nowhere.
Plain Python: it runs wherever a build does.

    scan.py                 the repository
    scan.py --built PATH... a build's output: folders, APKs, any files
"""

import hashlib
import io
import struct
import subprocess
import sys
import zipfile
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
IMAGES = {".png", ".ico", ".icns", ".bmp", ".svg", ".jpg", ".jpeg", ".webp", ".gif"}
# pictures that are not Commonty's logo: the app's interface glyphs, other
# systems' marks on the download page, maps, libraries, design mockups and
# tests' material
NOT_THE_LOGO = (
    "app/web/kit/icons/",
    "app/web/vendor/",
    # Monty's own drawings: his marks, arrow and costumes
    "app/web/monty/",
    "app/photos/map/",
    "workers/site/static/android.svg",
    "workers/site/static/apple.svg",
    "workers/site/static/linux.svg",
    "workers/site/static/windows11.svg",
    "docs/design/",
    # the games' covers, 300 by 450, not icons
    "app/web/screens/games/art/",
    # the user guide's pictures are screenshots of the app, not icons
    "docs/guide/",
    "app/core/src/message/fixtures/",
    "core/photos/codecs/tests/",
    "core/photos/render/tests/",
    "core/photos/import/tests/",
    "app/photos/tests/data/",
)
PNG = b"\x89PNG\r\n\x1a\n"


def tracked(root=ROOT):
    """the repository's files: git's list, or in a Nix build (which has git's
    files alone, and no git) all of them"""
    if (root / ".git").exists():
        out = subprocess.run(
            ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
            cwd=root, stdout=subprocess.PIPE, check=True,
        ).stdout.decode()
        return [f for f in out.split("\0") if f and (root / f).is_file()]
    return [p.relative_to(root).as_posix() for p in root.rglob("*") if p.is_file()]


def is_icon(path):
    """whether this file is a picture, or an Android drawable"""
    p = Path(path)
    android = p.suffix == ".xml" and "/res/" in path and p.parent.name.split("-")[0] in ("drawable", "mipmap")
    return p.suffix.lower() in IMAGES or android


def strays(files, made):
    """the icon files that neither generate.py made nor are another picture"""
    return sorted(
        f for f in files
        if is_icon(f) and f not in made and f != "app/logo/logo.svg" and not f.startswith(NOT_THE_LOGO)
    )


def pngs(data):
    """the PNGs in a file's bytes, itself or inside an .ico, .icns or the like"""
    at = data.find(PNG)
    while at >= 0:
        end = data.find(b"IEND", at)
        if end < 0:
            return
        yield data[at : end + 8]
        at = data.find(PNG, end)


def pixels(png):
    """what a PNG shows, as a hash that stays when it is packed again (Android's
    build rewrites them); None for what is not one, or of a kind nothing here or
    in Tauri's templates is"""
    try:
        return decode(png)
    except (struct.error, KeyError, IndexError, ValueError, zlib.error):
        return None


def decode(png):
    at, parts = 8, {}
    while at + 8 <= len(png):
        length, kind = struct.unpack(">I4s", png[at : at + 8])
        parts[kind] = parts.get(kind, b"") + png[at + 8 : at + 8 + length]
        at += length + 12
    width, height, depth, colour, _, _, interlace = struct.unpack(">IIBBBBB", parts[b"IHDR"])
    channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}.get(colour)
    if depth != 8 or interlace or channels is None or width * height > 1 << 22:
        return None
    raw, line, above, out = zlib.decompress(parts[b"IDAT"]), width * channels, bytearray(width * channels), bytearray()
    for y in range(height):
        start = y * (line + 1)
        how, row = raw[start], bytearray(raw[start + 1 : start + 1 + line])
        for i in range(line):
            a = row[i - channels] if i >= channels else 0
            b = above[i]
            c = above[i - channels] if i >= channels else 0
            if how == 1:
                row[i] = (row[i] + a) & 255
            elif how == 2:
                row[i] = (row[i] + b) & 255
            elif how == 3:
                row[i] = (row[i] + (a + b) // 2) & 255
            elif how == 4:
                pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
                row[i] = (row[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        above = row
        for x in range(0, line, channels):
            v = row[x : x + channels]
            if colour == 6:
                rgba = v
            elif colour == 2:
                clear = parts.get(b"tRNS") == bytes((0, v[0], 0, v[1], 0, v[2]))
                rgba = v + (b"\x00" if clear else b"\xff")
            elif colour == 3:
                i = v[0]
                alphas = parts.get(b"tRNS", b"")
                rgba = parts[b"PLTE"][3 * i : 3 * i + 3] + bytes((alphas[i] if i < len(alphas) else 255,))
            else:
                clear = colour == 0 and parts.get(b"tRNS") == bytes((0, v[0]))
                rgba = bytes((v[0],)) * 3 + bytes((v[1] if colour == 4 else 0 if clear else 255,))
            out += rgba if rgba[3] else b"\x00\x00\x00\x00"
    return hashlib.sha256(struct.pack(">II", width, height) + out).hexdigest()


def defaults():
    """the pixel hashes of every picture Tauri's templates start an app with"""
    lines = (HERE / "tauri-default.txt").read_text().splitlines()
    return {line for line in lines if line and not line.startswith("#")}


def default_icons(name, data, known):
    """where Tauri's default is in this file, a zip's (an APK's) entries too"""
    if data[:4] == b"PK\x03\x04":
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            return [f for entry in z.namelist() for f in default_icons(f"{name}!{entry}", z.read(entry), known)]
    return [name for png in pngs(data) if pixels(png) in known]


def scan_built(paths):
    known, found, seen = defaults(), [], 0
    for path in map(Path, paths):
        files = [path] if path.is_file() else [p for p in path.rglob("*") if p.is_file()]
        for f in files:
            seen += 1
            found += default_icons(str(f), f.read_bytes(), known)
    if not seen:
        found.append(f"nothing to look at in {' '.join(map(str, paths))}")
    return found


def scan_repository(root=ROOT):
    """against the committed icons: that they are what generate.py makes is
    test.py's to check"""
    made = set((root / "app/logo/outputs.txt").read_text().split())
    files = tracked(root)
    wrong = [f"{f}: an icon file app/logo/generate.py did not make" for f in strays(files, made)]
    wrong += [f"{f}: made by app/logo/generate.py, and gone" for f in sorted(made - set(files))]
    known = defaults()
    for f in files:
        if is_icon(f) and not f.startswith(NOT_THE_LOGO):
            wrong += [f"{n}: Tauri's default icon" for n in default_icons(f, (root / f).read_bytes(), known)]
    return wrong


if __name__ == "__main__":
    args = sys.argv[1:]
    if args[:1] == ["--built"]:
        wrong = [f"{n}: Tauri's default icon" for n in scan_built(args[1:])]
    elif not args:
        wrong = scan_repository()
    else:
        sys.exit(__doc__)
    print("\n".join(wrong) or "icons: as they should be")
    sys.exit(bool(wrong))
