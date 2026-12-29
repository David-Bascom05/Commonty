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

# "Commonty" for a TV's banner: Public Sans Bold (app/web/fonts) at 38 px as
# outlines, its baseline at 0, so that no machine's fonts decide how it looks
WORD = """
M14.27 0.38 Q10.43 0.38 7.64 -1.41 Q4.85 -3.2 3.34 -6.42 Q1.82 -9.64 1.82 -13.97 Q1.82 -18.29 3.32 -21.4
Q4.82 -24.51 7.61 -26.18 Q10.4 -27.85 14.27 -27.85 Q17.37 -27.85 19.79 -26.61 Q22.21 -25.36 23.7 -23.21
Q25.19 -21.06 25.47 -18.37 H19.64 Q19.38 -19.8 18.68 -20.91 Q17.98 -22.02 16.83 -22.66 Q15.69 -23.29 14.1
-23.29 Q12.18 -23.29 10.8 -22.36 Q9.41 -21.43 8.67 -19.36 Q7.92 -17.28 7.92 -13.89 Q7.92 -8.76 9.57 -6.47
Q11.21 -4.18 14.1 -4.18 Q15.69 -4.18 16.83 -4.91 Q17.98 -5.64 18.68 -6.85 Q19.38 -8.06 19.64 -9.49 H25.47
Q25.22 -7.54 24.52 -5.76 Q23.81 -3.99 22.52 -2.6 Q21.22 -1.21 19.19 -.42 Q17.17 0.38 14.27 0.38 Z M38.23
0.38 Q35.34 0.38 33.21 -.85 Q31.07 -2.09 29.9 -4.35 Q28.72 -6.61 28.72 -9.71 Q28.72 -12.8 29.89 -15.13
Q31.06 -17.45 33.2 -18.74 Q35.34 -20.03 38.25 -20.03 Q41.16 -20.03 43.28 -18.76 Q45.4 -17.49 46.56 -15.17
Q47.72 -12.86 47.72 -9.71 Q47.72 -6.75 46.59 -4.48 Q45.47 -2.21 43.35 -.91 Q41.23 0.38 38.23 0.38 Z M38.25
-3.74 Q39.71 -3.74 40.6 -4.6 Q41.49 -5.45 41.9 -6.85 Q42.3 -8.25 42.3 -9.9 Q42.3 -11.45 41.93 -12.84 Q41.56
-14.22 40.68 -15.08 Q39.79 -15.94 38.25 -15.94 Q36.78 -15.94 35.87 -15.13 Q34.97 -14.32 34.56 -12.94 Q34.15
-11.57 34.15 -9.9 Q34.15 -8.36 34.52 -6.95 Q34.9 -5.54 35.8 -4.64 Q36.69 -3.74 38.25 -3.74 Z M51.53 0
V-19.65 H56.96 V-16.86 Q57.85 -18.16 59.36 -19.09 Q60.88 -20.03 63.17 -20.03 Q64.18 -20.03 65.23 -19.67
Q66.28 -19.31 67.19 -18.61 Q68.11 -17.91 68.69 -16.88 Q69.63 -18.22 71.18 -19.12 Q72.73 -20.03 74.63 -20.03
Q75.73 -20.03 76.86 -19.66 Q77.99 -19.3 78.94 -18.48 Q79.89 -17.67 80.47 -16.31 Q81.06 -14.96 81.06 -12.97
V0 H75.5 V-12.27 Q75.5 -13.46 75.04 -14.17 Q74.58 -14.88 73.86 -15.19 Q73.14 -15.5 72.35 -15.5 Q71.62 -15.5
70.85 -15.21 Q70.09 -14.91 69.56 -14.27 Q69.03 -13.62 69.03 -12.57 V0 H63.5 V-12.76 Q63.5 -13.66 63.03
-14.27 Q62.56 -14.88 61.84 -15.19 Q61.12 -15.5 60.39 -15.5 Q59.62 -15.5 58.86 -15.18 Q58.1 -14.87 57.58
-14.22 Q57.07 -13.57 57.07 -12.57 V0 Z M85.56 0 V-19.65 H90.99 V-16.86 Q91.88 -18.16 93.39 -19.09 Q94.9
-20.03 97.2 -20.03 Q98.21 -20.03 99.26 -19.67 Q100.31 -19.31 101.22 -18.61 Q102.14 -17.91 102.72 -16.88
Q103.66 -18.22 105.21 -19.12 Q106.76 -20.03 108.66 -20.03 Q109.76 -20.03 110.89 -19.66 Q112.02 -19.3 112.97
-18.48 Q113.92 -17.67 114.5 -16.31 Q115.09 -14.96 115.09 -12.97 V0 H109.53 V-12.27 Q109.53 -13.46 109.07
-14.17 Q108.61 -14.88 107.89 -15.19 Q107.17 -15.5 106.38 -15.5 Q105.65 -15.5 104.88 -15.21 Q104.12 -14.91
103.59 -14.27 Q103.06 -13.62 103.06 -12.57 V0 H97.53 V-12.76 Q97.53 -13.66 97.06 -14.27 Q96.59 -14.88 95.87
-15.19 Q95.15 -15.5 94.42 -15.5 Q93.65 -15.5 92.89 -15.18 Q92.13 -14.87 91.61 -14.22 Q91.1 -13.57 91.1
-12.57 V0 Z M128.15 0.38 Q125.27 0.38 123.13 -.85 Q121 -2.09 119.82 -4.35 Q118.65 -6.61 118.65 -9.71 Q118.65
-12.8 119.82 -15.13 Q120.99 -17.45 123.13 -18.74 Q125.26 -20.03 128.18 -20.03 Q131.08 -20.03 133.21 -18.76
Q135.33 -17.49 136.49 -15.17 Q137.65 -12.86 137.65 -9.71 Q137.65 -6.75 136.52 -4.48 Q135.39 -2.21 133.27
-.91 Q131.15 0.38 128.15 0.38 Z M128.18 -3.74 Q129.64 -3.74 130.53 -4.6 Q131.42 -5.45 131.82 -6.85 Q132.23
-8.25 132.23 -9.9 Q132.23 -11.45 131.86 -12.84 Q131.49 -14.22 130.61 -15.08 Q129.72 -15.94 128.18 -15.94
Q126.7 -15.94 125.8 -15.13 Q124.9 -14.32 124.49 -12.94 Q124.07 -11.57 124.07 -9.9 Q124.07 -8.36 124.45 -6.95
Q124.83 -5.54 125.72 -4.64 Q126.62 -3.74 128.18 -3.74 Z M141.45 0 V-19.65 H146.91 V-16.86 Q147.36 -17.59
148.1 -18.26 Q148.84 -18.94 149.95 -19.38 Q151.07 -19.82 152.62 -19.82 Q154.41 -19.82 155.98 -19.12 Q157.55
-18.42 158.52 -16.91 Q159.49 -15.39 159.49 -12.97 V0 H153.93 V-12.27 Q153.93 -13.88 152.98 -14.68 Q152.03
-15.47 150.67 -15.47 Q149.76 -15.47 148.92 -15.15 Q148.07 -14.83 147.53 -14.18 Q147 -13.54 147 -12.57 V0 Z
M172.46 0.21 Q169.86 0.21 168.45 -.46 Q167.04 -1.13 166.49 -2.32 Q165.94 -3.51 165.94 -5.09 V-15.79 H162.75
V-19.65 H166.12 L167.52 -25.57 H171.48 V-19.67 H175.84 V-15.79 H171.48 L171.5 -5.32 Q171.5 -4.59 171.69
-4.24 Q171.87 -3.9 172.26 -3.79 Q172.65 -3.68 173.26 -3.68 H175.9 V-.27 Q175.51 -.1 174.7 0.05 Q173.9 0.21
172.46 0.21 Z M182.89 6.27 Q180.87 6.27 180.04 5.94 Q179.22 5.6 179.22 5.6 V2.07 L181.16 2.14 Q182.43 2.22
183.21 2.03 Q183.99 1.83 184.39 1.5 Q184.8 1.17 184.97 0.82 Q185.15 0.47 185.23 0.26 L185.59 -.82 L177.95
-19.65 H183.44 L188.15 -6.83 L192.91 -19.65 H198.34 L190.38 0.11 Q189.35 2.62 188.2 3.95 Q187.06 5.29 185.74
5.78 Q184.42 6.27 182.89 6.27 Z
"""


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
    # a TV's home screen: the logo and the name, 160 by 90dp at xhdpi, on the
    # app's own background
    word = f'<path transform="translate(98.4 104.1)" d="{" ".join(WORD.split())}" fill="#FFFFFF"/>'
    banner = panel(320, 180, "#0F1F33", logo, 23, 59, 62).removesuffix("</svg>") + word + "</svg>"
    out[f"{res}/drawable-xhdpi/tv_banner.png"] = render(banner, 320, 180)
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
