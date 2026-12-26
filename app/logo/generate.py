#!/usr/bin/env python3
"""Every icon Commonty shows, made from app/logo/logo.svg. Nothing else draws
the logo: change the source or this script, run app/logo/make.sh and commit
what it writes (app/logo/README.md).

    generate.py <root>    writes every output under <root>

Needs rsvg-convert (librsvg) and magick (ImageMagick), as build tools only.

Small sizes: an icon shown at 32 px or less is the same three shapes with no
margin around the tile, the arc's stroke a third wider and the dot's radius
3 instead of 2.5 (SMALL, STROKE, DOT).
"""

import os
import struct
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET
from pathlib import Path

SOURCE = Path(__file__).resolve().parent / "logo.svg"
APP_ID = "org.commonty.app"

SMALL = 32  # px: at this size and below, the small drawing
STROKE = 4 / 3  # its arc, times the source's stroke
DOT = 6 / 5  # its dot, times the source's radius


class Logo:
    """the source's shapes and colours"""

    def __init__(self, path=SOURCE):
        root = ET.parse(path).getroot()
        by_id = {e.get("id"): e for e in root if e.get("id")}
        tile, arc, dot = by_id["tile"], by_id["arc"], by_id["dot"]
        self.box = float(root.get("viewBox").split()[2])
        self.x = float(tile.get("x"))
        self.side = float(tile.get("width"))
        self.rx = float(tile.get("rx"))
        self.tile = tile.get("fill")
        self.tile_on_light = tile.get("data-on-light")
        self.arc = arc.get("d")
        self.arc_colour = arc.get("stroke")
        self.stroke = float(arc.get("stroke-width"))
        self.cx, self.cy, self.r = dot.get("cx"), dot.get("cy"), float(dot.get("r"))
        self.dot_colour = dot.get("fill")

    def glyph(self, small=False, colour=None):
        """the arc and the dot, in the source's units"""
        stroke = self.stroke * (STROKE if small else 1)
        r = self.r * (DOT if small else 1)
        return (
            f'<path d="{self.arc}" fill="none" stroke="{colour or self.arc_colour}" '
            f'stroke-width="{num(stroke)}" stroke-linecap="round"/>'
            f'<circle cx="{self.cx}" cy="{self.cy}" r="{num(r)}" fill="{colour or self.dot_colour}"/>'
        )

    def rect(self, fill=None, square=False):
        return (
            f'<rect x="{num(self.x)}" y="{num(self.x)}" width="{num(self.side)}" height="{num(self.side)}" '
            f'rx="{0 if square else num(self.rx)}" fill="{fill or self.tile}"/>'
        )

    def view(self, margin):
        """a viewBox around the tile, `margin` of the canvas clear on each side"""
        side = self.side / (1 - 2 * margin)
        start = self.x + self.side / 2 - side / 2
        return f"{num(start)} {num(start)} {num(side)} {num(side)}"

    def svg(self, small=False, fill=None, view=None, square=False, size=None):
        # the source's own margin, or none when small
        view = view or (self.view(0) if small else f"0 0 {num(self.box)} {num(self.box)}")
        dims = f' width="{size}" height="{size}"' if size else ""
        return (
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}"{dims}>'
            f"{self.rect(fill, square)}{self.glyph(small)}</svg>\n"
        )


def num(v):
    return f"{v:.4f}".rstrip("0").rstrip(".")


def render(svg, width, height=None):
    """the SVG as PNG bytes, the same for the same input"""
    return subprocess.run(
        ["rsvg-convert", "--width", str(width), "--height", str(height or width), "--format", "png"],
        input=svg.encode(),
        stdout=subprocess.PIPE,
        check=True,
    ).stdout


def bmp(png):
    """24-bit BMP, what the Windows installers read"""
    with tempfile.TemporaryDirectory() as d:
        src, dst = Path(d, "in.png"), Path(d, "out.bmp")
        src.write_bytes(png)
        magick = "magick" if any(Path(p, "magick").exists() for p in os.environ["PATH"].split(os.pathsep)) else "convert"
        subprocess.run([magick, str(src), "-background", "white", "-flatten", "-type", "truecolor", f"BMP3:{dst}"], check=True)
        return dst.read_bytes()


def ico(images):
    """a Windows .ico of PNGs, in the order given"""
    head = struct.pack("<HHH", 0, 1, len(images))
    at = len(head) + 16 * len(images)
    entries, data = b"", b""
    for size, png in images:
        entries += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(png), at + len(data))
        data += png
    return head + entries + data


def icns(images):
    """a macOS .icns of PNGs, by their type codes"""
    body = b"".join(kind.encode() + struct.pack(">I", len(png) + 8) + png for kind, png in images)
    return b"icns" + struct.pack(">I", len(body) + 8) + body


def panel(width, height, background, logo, at_x, at_y, side, fill=None):
    """a rectangle of `background` with the logo, `side` px, at (at_x, at_y)"""
    inner = logo.svg(fill=fill, size=side).replace("<svg ", f'<svg x="{at_x}" y="{at_y}" ', 1)
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}">'
        f'<rect width="{width}" height="{height}" fill="{background}"/>{inner}</svg>'
    )


def vector(logo, dp, scale, shift, colour=None, small=False):
    """an Android vector drawable of the glyph alone: `dp` square, the source's
    units times `scale` moved by `shift`"""
    stroke = logo.stroke * (STROKE if small else 1)
    r = logo.r * (DOT if small else 1)
    cx, cy = float(logo.cx), float(logo.cy)
    circle = f"M{num(cx - r)},{num(cy)}a{num(r)},{num(r)} 0 1,0 {num(2 * r)},0a{num(r)},{num(r)} 0 1,0 -{num(2 * r)},0z"
    return f"""<?xml version="1.0" encoding="utf-8"?>
<!-- made by app/logo/generate.py from app/logo/logo.svg: do not edit -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="{dp}dp"
    android:height="{dp}dp"
    android:viewportWidth="{dp}"
    android:viewportHeight="{dp}">
    <group
        android:scaleX="{num(scale)}"
        android:scaleY="{num(scale)}"
        android:translateX="{num(shift[0])}"
        android:translateY="{num(shift[1])}">
        <path
            android:pathData="{logo.arc}"
            android:strokeColor="{colour or logo.arc_colour}"
            android:strokeLineCap="round"
            android:strokeWidth="{num(stroke)}" />
        <path
            android:fillColor="{colour or logo.dot_colour}"
            android:pathData="{circle}" />
    </group>
</vector>
"""


ADAPTIVE = """<?xml version="1.0" encoding="utf-8"?>
<!-- made by app/logo/generate.py from app/logo/logo.svg: do not edit -->
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@color/ic_logo_tile" />
    <foreground android:drawable="@drawable/ic_logo_foreground" />
    <monochrome android:drawable="@drawable/ic_logo_monochrome" />
</adaptive-icon>
"""

# An adaptive icon's layers are 108dp, of which a mask shows about the middle
# 72dp and every mask the middle 66dp circle. The tile fills the 72.
LAYER, SHOWN = 108, 72


def android(logo):
    res = "app/android/app/src/main/res"
    out = {}
    scale = SHOWN / logo.side
    shift = LAYER / 2 - (logo.x + logo.side / 2) * scale
    out[f"{res}/drawable/ic_logo_foreground.xml"] = vector(logo, LAYER, scale, (shift, shift))
    out[f"{res}/drawable/ic_logo_monochrome.xml"] = vector(logo, LAYER, scale, (shift, shift), colour="#000000")
    # the status bar draws the notification icon's alpha alone, at 24dp: the
    # small glyph in white, centred, 2dp clear at its widest
    stroke, r = logo.stroke * STROKE, logo.r * DOT
    left, right = 11 - stroke / 2, 25 + stroke / 2
    top, bottom = 14 - stroke / 2, float(logo.cy) + r
    s = 20 / (right - left)
    at = (12 - (left + right) / 2 * s, 12 - (top + bottom) / 2 * s)
    out[f"{res}/drawable/ic_stat_logo.xml"] = vector(logo, 24, s, at, colour="#FFFFFF", small=True)
    out[f"{res}/mipmap-anydpi-v26/ic_launcher.xml"] = ADAPTIVE
    out[f"{res}/mipmap-anydpi-v26/ic_launcher_round.xml"] = ADAPTIVE
    out[f"{res}/values/ic_logo_tile.xml"] = f"""<?xml version="1.0" encoding="utf-8"?>
<!-- made by app/logo/generate.py from app/logo/logo.svg: do not edit -->
<resources>
    <color name="ic_logo_tile">{logo.tile}</color>
</resources>
"""
    return out


def at(logo, px, **kw):
    """the icon at `px` pixels, by the small-size rule"""
    return render(logo.svg(small=px <= SMALL, **kw), px)


# Apple's grid: the tile 824 of 1024, clear around it
MAC_MARGIN = 100 / 1024
# icns type, pixels, and the size it is shown at (a @2x image's half)
ICNS = [
    ("icp4", 16, 16), ("icp5", 32, 32), ("icp6", 64, 64), ("ic07", 128, 128), ("ic08", 256, 256),
    ("ic09", 512, 512), ("ic10", 1024, 512), ("ic11", 32, 16), ("ic12", 64, 32), ("ic13", 256, 128),
    ("ic14", 512, 256),
]
# Windows picks by size; 32 first, which is what reads only one takes
ICO = [32, 16, 20, 24, 40, 48, 64, 96, 128, 256]
HICOLOR = [16, 20, 24, 32, 48, 64, 128, 256, 512]


def desktop(logo):
    icons = "app/tauri/icons"
    out = {
        f"{icons}/32x32.png": at(logo, 32),
        f"{icons}/128x128.png": at(logo, 128),
        f"{icons}/128x128@2x.png": at(logo, 256),
        f"{icons}/icon.png": at(logo, 512),
        f"{icons}/icon.ico": ico([(n, at(logo, n)) for n in ICO]),
        f"{icons}/icon.icns": icns(
            [(k, render(logo.svg(small=shown <= SMALL, view=logo.view(MAC_MARGIN)), px)) for k, px, shown in ICNS]
        ),
    }
    # the macOS menu bar: black on clear, which the system tints (22pt at 2x)
    template = (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{logo.view(0)}">'
        f'<g transform="translate(18 18) scale(1.5) translate(-18 -19.75)">{logo.glyph(small=True, colour="#000000")}</g></svg>'
    )
    out[f"{icons}/tray-template.png"] = render(template, 44)
    for n in HICOLOR:
        out[f"{icons}/linux/hicolor/{n}x{n}/apps/{APP_ID}.png"] = at(logo, n)
    out[f"{icons}/linux/hicolor/scalable/apps/{APP_ID}.svg"] = logo.svg()
    # the Windows installers: NSIS's header and side picture, MSI's banner
    # and first page (WiX writes its words over the white)
    white, navy = "#FFFFFF", logo.tile_on_light
    for name, w, h, svg in [
        ("nsis-header", 150, 57, panel(150, 57, white, logo, 101, 8, 41)),
        ("nsis-sidebar", 164, 314, panel(164, 314, navy, logo, 34, 40, 96, fill=logo.tile)),
        ("wix-banner", 493, 58, panel(493, 58, white, logo, 438, 8, 42)),
        (
            "wix-dialog", 493, 312,
            panel(493, 312, white, logo, 34, 40, 96, fill=logo.tile).replace(
                'fill="#FFFFFF"/>', f'fill="#FFFFFF"/><rect width="164" height="312" fill="{navy}"/>', 1
            ),
        ),
    ]:
        out[f"{icons}/{name}.bmp"] = bmp(render(svg, w, h))
    return out


def web(logo):
    kit = "app/web/kit"
    return {
        # the app's own logo: on dark, and on light
        f"{kit}/logo-light.svg": logo.svg(),
        f"{kit}/logo.svg": logo.svg(fill=logo.tile_on_light),
        # git.commonty.org's tab
        f"{kit}/favicon.svg": logo.svg(small=True),
        # the browser extension: its button and the browser's list
        "app/extension/icons/32.png": at(logo, 32),
        "app/extension/icons/128.png": at(logo, 128),
    }


def site(logo):
    static = "workers/site/static"
    mark = logo.svg().replace("<svg ", '<svg width="24" height="24" aria-hidden="true" ', 1)
    # the header's mark, without the file's own namespace: it is inline
    mark = mark.replace('xmlns="http://www.w3.org/2000/svg" ', "")
    social = panel(1200, 630, logo.tile_on_light, logo, 440, 155, 320, fill=logo.tile)
    return {
        "workers/site/partials/mark.html": mark,
        f"{static}/icon.svg": logo.svg(small=True),
        # iOS cuts the corners itself
        f"{static}/apple-touch-icon.png": render(logo.svg(view=logo.view(0), square=True), 180),
        f"{static}/social.png": render(social, 1200, 630),
        "workers/status/static/assets/icon.svg": logo.svg(small=True),
    }


def boot(logo):
    """the installer stick's boot menus: the logo above where the menu is"""
    bg = logo.tile_on_light
    return {
        "os/installer/splash-bios.png": render(panel(800, 600, bg, logo, 352, 40, 96, fill=logo.tile), 800, 600),
        "os/installer/splash-efi.png": render(panel(1024, 768, bg, logo, 448, 56, 128, fill=logo.tile), 1024, 768),
    }


def outputs(logo=None):
    """every output, by its path in the repository"""
    logo = logo or Logo()
    out = {}
    for make in (android, desktop, web, site, boot):
        out.update(make(logo))
    return {path: data.encode() if isinstance(data, str) else data for path, data in sorted(out.items())}


def main(root):
    made = outputs()
    # what the scan without the tools holds the repository to (scan.py)
    Path(root, "app/logo/outputs.txt").parent.mkdir(parents=True, exist_ok=True)
    Path(root, "app/logo/outputs.txt").write_text("".join(f"{p}\n" for p in made))
    for path, data in made.items():
        dst = Path(root, path)
        dst.parent.mkdir(parents=True, exist_ok=True)
        dst.write_bytes(data)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
