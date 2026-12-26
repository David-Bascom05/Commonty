# The window and the look at it, for icon-lines.sh.
#   icon-lines.py window <address> <file written when the page is ready> [plain]
#     plain: drawn without layers, as on a device whose graphics cannot
#   icon-lines.py look <picture> <the picture before it> <scale>
import sys


def window(address, ready, plain=False):
    import gi

    gi.require_version("Gtk", "3.0")
    gi.require_version("WebKit2", "4.1")
    from gi.repository import Gtk, WebKit2

    w = Gtk.Window()
    w.set_decorated(False)
    w.fullscreen()
    view = WebKit2.WebView()
    view.get_settings().set_hardware_acceleration_policy(getattr(WebKit2.HardwareAccelerationPolicy, "NEVER" if plain else "ALWAYS"))

    def titled(v, _):
        if (v.get_title() or "").startswith("ready"):
            with open(ready, "w") as f:
                f.write(v.get_title())

    view.connect("notify::title", titled)
    w.add(view)
    view.load_uri(address)
    w.show_all()
    Gtk.main()


# 0: the two halves are the same; 1: they are not; 2: not drawn yet
def look(picture, before, scale):
    from PIL import Image, ImageChops

    now, was = (Image.open(f).convert("L") for f in (picture, before))
    size = (round(632 * scale), round(392 * scale))
    half = lambda x: now.crop((x, 0, x + size[0], size[1]))
    page, own = half(0), half(round(640 * scale))
    # a third of the cells' rows with no ink: still being drawn
    inked = sum(page.crop((0, round((r * 24 + 4) * scale), size[0], round((r * 24 + 20) * scale))).getextrema()[0] < 128 for r in range(16))
    if ImageChops.difference(now, was).getbbox() or inked < 16 or own.getextrema()[0] >= 128:
        return 2
    apart = ImageChops.difference(page, own)
    pixels = sum(apart.histogram()[13:])
    if pixels:
        x, y = apart.point(lambda v: 255 if v > 12 else 0).getbbox()[:2]
        print(f"scale {scale}: {pixels} pixels differ in icons with a layer of their own, the first at {x}, {y}")
        return 1
    print(f"scale {scale}: the same")
    return 0


if sys.argv[1] == "window":
    window(sys.argv[2], sys.argv[3], sys.argv[4:] == ["plain"])
else:
    sys.exit(look(sys.argv[2], sys.argv[3], float(sys.argv[4])))
