#!/usr/bin/env python3
"""Jumps in the Movies player, seen on the screen of the app's own window.

For each kind of film (jump-film.sh), 200 jumps, near and far, on and back
(app/tauri/src/walk_jumps.js). The hidden display's memory is read about 60
times a second meanwhile: after every jump the picture is the one from before
it, or a whole one of the place jumped to. Never a green, broken, black or
foreign one, not for two readings in a row (one alone can be a picture the
window was half way through drawing).

Made-up films, a display of its own (Xvfb) and an empty home: nothing of the
person's is read or shown, nothing is heard, and all of it is deleted after.

  jumps.py <commonty-app, from "cargo build -p commonty-app"> [kind.way ...]

kinds as in jump-film.sh; ways: mp4 (played as it is), mkv (rewrapped),
converted (encoded again). With none named, all of CASES. A size can follow
(hevc.mkv@1920x1080), else 640x360.
  --jumps 200   how many for each film
  --jobs 2      windows at once
  --gpu         decoded and drawn by this computer's graphics chip where its
                drivers do it, as in a person's window; else all in software
  --green       for a computer whose graphics chip shows wrong (green)
                pictures: --gpu and --hand with GREEN's films, at the sizes
                films have; every picture on the window's screen is compared
                with what ffmpeg decodes in software, the wrong ones are kept
                with the right one beside them (DIR, or ./green-pictures), and
                at the end each film's decoder, format and size are named
  --hand        by the display's own keyboard and mouse (xdotool), as a person
                skips about: arrows tapped and held, the bar dragged and
                clicked, half of it while the film is paused
  --keep DIR    keeps the logs and a picture of each wrong moment there
"""
import argparse
import concurrent.futures
import itertools
import json
import mmap
import os
import pathlib
import re
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import time

HERE = pathlib.Path(__file__).resolve().parent
CASES = ["h264.mp4", "h264.mkv", "h264.converted", "h264-far.mp4", "h264-far.mkv", "h264-open.mp4", "h264-open.mkv", "hevc.mp4", "hevc.mkv",
         "hevc10-open.mp4", "hevc10-open.mkv", "hevc10-open.converted", "av1-10.mp4", "av1-10.mkv", "av1-10.converted"]
# sizes a chip's decoder pads its pictures for (1080 and 804 lines are no
# whole number of blocks), and the formats it decodes
GREEN = [f"{kind}@{size}" for size in ("640x360", "1280x720", "1920x1080", "1920x804", "3840x2160")
         for kind in ("h264.mp4", "h264.mkv", "hevc.mp4", "hevc10.mkv", "av1.mp4", "av1-10.mkv")]
FPS = 24
# ms the picture from before a jump may stand after the player landed
LATE = 1000
# every film's picture is measured on this grid, whatever its size
FILM = (640, 360)
# the software decode each picture is compared with: this many blocks of it
GRID = (64, 36)
# how far a colour may be from it, and in how many of the places looked at
# (the window's own rounding and scaling stay well under it)
OFF, SOME = 40, 0.08
# the walk's steps before the player that these runs do without
SKIP = ("Login,SecurityKey,Recovery,RecoveryShow,RecoveryCheck,RecoveryCheckWrong,Approve,ApproveOlder,ApproveCompare,TypeCode,TypedCode,Welcome,"
        "Scanned,ScannedCompare,Join,PickName,PinSix,PinShort,Home,Docs,MoviesFirstPaint,MoviesRibbon,MoviesPlay,MoviesSeek,MoviesNoCaptions,MoviesClose,"
        "MoviesImport,MoviesSlow,MoviesTmdb,MoviesOpenFails,MoviesEmpty,MoviesFull,MoviesUnread,MoviesSettings,MoviesRemove,MoviesTrash,MoviesRestored")


# the windows open now, each its own process group
running = set()


def end(pid):
    running.discard(pid)
    try:
        os.killpg(pid, signal.SIGKILL)
    except ProcessLookupError:
        pass


class Screen:
    """The hidden display's memory (Xvfb -fbdir: an XWD file)."""

    def __init__(self, path):
        with open(path, "rb") as f:
            self.m = mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ)
        head = struct.unpack(">20I", self.m[:80])
        self.at = head[0] + head[19] * 12
        self.width, self.height, self.line = head[4], head[5], head[12]

    def rgb(self, x, y):
        i = self.at + int(y) * self.line + int(x) * 4
        b, g, r = self.m[i], self.m[i + 1], self.m[i + 2]
        return r, g, b

    def save(self, path):
        rows = (self.m[self.at + y * self.line:self.at + y * self.line + self.width * 4] for y in range(self.height))
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "bgr0", "-s", f"{self.width}x{self.height}",
                        "-i", "-", "-frames:v", "1", str(path)], input=b"".join(rows), check=False)


def picture_in(box, size):
    """Where the film's picture is inside the video's box (contained in it),
    and how large FILM's grid is there."""
    x, y, w, h = box
    s = min(w / size[0], h / size[1])
    pw, ph = size[0] * s, size[1] * s
    return x + (w - pw) / 2, y + (h - ph) / 2, pw / FILM[0], ph / FILM[1]


def decoded(film, out):
    """Every picture of the film as ffmpeg decodes it in software, in GRID blocks."""
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-hwaccel", "none", "-i", str(film), "-an", "-vf",
                    f"scale={GRID[0]}:{GRID[1]}:flags=area:in_color_matrix=bt709:in_range=tv,format=rgb24", "-f", "rawvideo", str(out)], check=True)
    with open(out, "rb") as f:
        return mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ)


def read(screen, box, size=FILM, right=None):
    """The number of the picture on the screen, and what is wrong with it."""
    ox, oy, sx, sy = picture_in(box, size)
    at = lambda x, y: screen.rgb(ox + x * sx, oy + y * sy)
    n = half = green = dark = 0
    for k in range(12):
        lum = sum(sum(at(k * 52 + 30 + dx, y)) for dx in (-9, 0, 9) for y in (105, 115, 125)) / 27
        if lum > 150:
            n |= 1 << k
        elif lum > 70:
            half += 1
    # colours: beside the middle (the play button) and below the film's name
    places = [(x, y) for y in (45, 55, 65, 165, 175, 195, 215, 235) for x in range(135 if y < 80 else 15, 630, 20) if not 240 < x < 400]
    spots = [at(x, y) for x, y in places]
    one = GRID[0] * GRID[1] * 3
    other = 0
    for (x, y), (r, g, b) in zip(places, spots):
        green += g > r + 24 and g > b + 24
        dark += r + g + b < 36
        if right and (n + 1) * one <= len(right):
            i = n * one + (y // 10 * GRID[0] + x // 10) * 3
            if max(abs(r - right[i]), abs(g - right[i + 1]), abs(b - right[i + 2])) > OFF:
                # a point beside a block's average, where colours change fast:
                # wrong is what is nowhere around it either
                around = [i + dy * GRID[0] * 3 + dx * 3 for dy in (-1, 0, 1) for dx in (-1, 0, 1)
                          if 0 <= x // 10 + dx < GRID[0] and 0 <= y // 10 + dy < GRID[1]]
                other += any(not min(right[j + c] for j in around) - OFF <= v <= max(right[j + c] for j in around) + OFF for c, v in enumerate((r, g, b)))
    wrong = [w for w, is_so in (("green", green > 3), ("black", dark > len(spots) * 0.8), ("bars half way", half > 0),
                               ("not as decoded in software", other > len(spots) * SOME)) if is_so]
    return n, wrong


def judge(jump, readings):
    """The readings during a jump that are neither from before it nor of its
    place, and how long after it landed the picture from before still stood
    (that is what a slow decoder shows; the jump is bad when it is LATE).
    The readings in runs: those of a run came one straight after another."""
    until = jump["landed"] or jump["seen"][-1][0]
    out, run, stood = [], [], 0
    # what was on the screen when it began (the one before this jump may have
    # begun it: jumps come faster than a slow computer draws)
    was = next((n for when, n, wrong in reversed(readings) if when < jump["t0"] and not wrong), None)

    def ended():
        # the display's memory read while a picture is copied into it shows the
        # old one below the new; a broken picture stands far longer
        if len(run) > 1 and not (run[-1][0] - run[0][0] < 100 and all(w == ["bars half way"] for _, _, w in run)):
            out.append(list(run))
    for when, n, wrong in readings:
        if not jump["t0"] <= when <= jump["seen"][-1][0]:
            continue
        # where the film was in the last 0.4 s
        right = any(when - 400 <= t <= when + 120 and -10 <= n - at * FPS / 1000 <= 6 for t, at in jump["seen"])
        # or still a picture from before the jump, or of a place it went by
        # (one jump on another's heels), which played on for a moment
        # (a slow computer's screen is behind its film: from what it showed as
        # the jump began to where the film was then, one after another)
        if not right and (n == was or was is not None and was <= n <= jump["from"] * FPS / 1000 and n - was <= FPS or any(t <= until and -10 <= n - at * FPS / 1000 <= 6 for t, at in jump["seen"])
                          or 0 <= n - jump["from"] * FPS / 1000 + 10 <= (until - jump["t0"]) * FPS / 1000 + 16):
            stood = max(stood, when - until)
            right = when <= until + LATE
        if wrong or not right:
            run.append((when, n, wrong))
        else:
            ended()
            run = []
    ended()
    return out, stood


def black_and_wrong(runs):
    """Of a jump's runs of wrong readings: how long the screen was black in all, ms,
    and those that show something wrong. (One between the two is the screen
    read while it is drawn)"""
    black, rest = 0, []
    for run in runs:
        for dark, group in itertools.groupby(run, lambda w: "black" in w[2] and "green" not in w[2]):
            group = list(group)
            if dark:
                black += group[-1][0] - group[0][0] + 16
            elif len(group) > 1:
                rest += group
    return black, rest


def times(took):
    """What each sort of jump took until its picture was on the screen: the
    middle one, and the one that nine in ten were faster than."""
    out = []
    for name in ("short on", "short back", "long on", "long back"):
        t = sorted(took.get(name, []))
        if t:
            out.append(f"{name} {t[len(t) // 2]:.0f} ms (nine in ten {t[len(t) * 9 // 10]:.0f}, {len(t)} jumps)")
    return "; ".join(out)


# the jumps that are one act each (walk_jumps.js), by the page's own keys and
# bar; by hand the time to press is in them, and they are not timed
SINGLE = {0, 1, 2, 3, 5, 6}


def player(logs, case):
    """What the window's player decoded the film with, and what came out."""
    said = "".join(f.read_text(errors="replace") for f in logs.glob(f"{case}-gst-*.log"))
    made = re.findall(r'creating element "([\w-]+)"', said)
    dec = [e for e in dict.fromkeys(made) if re.search(r"(264|265|av1|vp9|hevc)(lp|_v4l2)?dec|^avdec_(h26|hevc|av1|vp)|dav1d|^openh264dec", e.lower())]
    out = dict.fromkeys(re.findall(r"in(?:caps)?[^\n]{0,40}video/x-raw(\([^)]*\))?[^\n]*?format=\(string\)\{?\s*([A-Za-z0-9_]+)[^\n]*?width=\(int\)(\d+), height=\(int\)(\d+)", said))
    return ", ".join(dec) or "no decoder named", "; ".join(f"{f} {w}x{h}{' ' + m if m else ''}" for m, f, w, h in list(out)[:3]) or "no format named"


def press(d, said, what):
    """One thing done with the hidden display's own keyboard or mouse."""
    display = re.search(rb"on Xvfb (:\d+)", said)[1].decode()
    env = {**os.environ, "DISPLAY": display, "XAUTHORITY": str(next((d / "tmp").glob("xvfb-run.*/Xauthority")))}
    if "keys" in what:
        # held, a key comes again about 30 times a second
        do = [x for k in what["keys"] for x in ("key", k, "sleep", "0.033" if len(what["keys"]) > 2 else "0.06")]
    else:
        at = what.get("drag") or [what["click"]]
        do = ["mousemove", *map(str, at[0]), "sleep", "0.05", "mousedown", "1"]
        for (x0, y0), (x1, y1) in zip(at, at[1:]):
            for k in range(1, 16):
                do += ["mousemove", str(round(x0 + (x1 - x0) * k / 15)), str(round(y0 + (y1 - y0) * k / 15)), "sleep", "0.03"]
        do += ["sleep", "0.04", "mouseup", "1"]
    subprocess.run(["xdotool", *do], env=env, check=True)


def one(app, case, a, root, logs):
    kind, way = case.partition("@")[0].rsplit(".", 1)
    size = case.partition("@")[2] or "x".join(map(str, FILM))
    pixels = tuple(map(int, size.split("x")))
    d = root / case
    for sub in ("data", "config", "cache", "state", "run", "tmp", "etc", "fb"):
        (d / sub).mkdir(parents=True)
    (d / "run").chmod(0o700)
    film = d / f"Jump.Film.2020.{'mp4' if way == 'mp4' else 'mkv'}"
    subprocess.run(["bash", str(HERE / "jump-film.sh"), "ffmpeg", kind, str(film), size], check=True)
    right = decoded(film, d / "right.rgb")
    env = {k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DBUS_SESSION_BUS_ADDRESS")}
    env.update(HOME=str(d), XDG_DATA_HOME=str(d / "data"), XDG_CONFIG_HOME=str(d / "config"),
               XDG_CACHE_HOME=str(d / "cache"), XDG_STATE_HOME=str(d / "state"), XDG_RUNTIME_DIR=str(d / "run"),
               XDG_CONFIG_DIRS=str(d / "etc"), TMPDIR=str(d / "tmp"), GDK_BACKEND="x11", PULSE_SERVER="unix:/nonexistent",
               GST_PLUGIN_FEATURE_RANK="fakeaudiosink:MAX", WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS="1",
               WALK_MOVIE=str(film), WALK_JUMPS=str(a.jumps), WALK_SECTIONS="movies", WALK_SKIP=SKIP)
    # what the window's player decodes with, and what comes out of it
    env.update(GST_DEBUG="GST_ELEMENT_FACTORY:4,glupload:5,glcolorconvert:5,videoconvertscale:4,webkitmediaplayer:2" + os.environ.get("JUMPS_GST", ""), GST_DEBUG_NO_COLOR="1", GST_DEBUG_FILE=str(d / "gst-%p.log"))
    if way == "converted":
        env["WALK_MOVIE_CONVERT"] = "1"
    if a.hand:
        env["WALK_JUMPS_HAND"] = "1"
    if a.edge:
        env["WALK_JUMPS_EDGE"] = "1"
    if a.gpu:
        # (the hidden display has no chip of its own to offer)
        node = sorted(pathlib.Path("/dev/dri").glob("renderD*"))
        if node:
            env.update(WEBKIT_WEB_RENDER_DEVICE_FILE=str(node[0]))
    else:
        env.update(LIBGL_ALWAYS_SOFTWARE="1", GALLIUM_DRIVER="llvmpipe")
    log = logs / f"{case}.log"
    bad, jumps, count, late, again, first, stands, p = [], 0, 0, 0, 0, [], [], None
    blacks, rights = [], []
    took = {}
    hands = concurrent.futures.ThreadPoolExecutor(1)
    try:
        with open(log, "wb") as out, open(log, "rb") as said:
            # a display of its own, which the walk checks is a hidden one
            p = subprocess.Popen(["xvfb-run", "-a", "-s", f"-screen 0 1400x900x24 -fbdir {d / 'fb'}", "dbus-run-session", "--", str(app), "--walk"],
                                 env=env, stdout=out, stderr=out, start_new_session=True)
            running.add(p.pid)
            screen, box, readings, rest, shots = None, None, [], b"", 0
            started = time.monotonic()
            while p.poll() is None and time.monotonic() - started < a.limit:
                if box is None:
                    time.sleep(0.05)
                else:
                    now = time.time() * 1000
                    readings.append((now, *read(screen, box, pixels, right)))
                    count += 1
                    # a wrong moment kept as it was seen
                    odd = [w for _, _, w in readings[-2:] if w and not (a.black and w == ["black"])]
                    if len(odd) > 1 and shots < 5:
                        shots += 1
                        screen.save(logs / f"{case}-{shots}.png")
                        rights.append((shots, readings[-1][1]))
                    time.sleep(max(0.0, 0.016 - (time.time() - now / 1000)))
                rest += said.read()
                *lines, rest = rest.split(b"\n")
                for line in lines:
                    h = re.search(rb"hand (\{.*\})", line)
                    if h:
                        hands.submit(press, d, log.read_bytes()[:4000], json.loads(h[1])).add_done_callback(
                            lambda f: f.exception() and print(f"      {case}: {f.exception()}", flush=True))
                    m = re.search(rb"jump (\{.*\})", line)
                    if not m:
                        continue
                    j = json.loads(m[1])
                    j["seen"] = [s for s in j["seen"] if s[1] is not None]
                    # the first jump says where the picture is; judged from the next on
                    if box is None:
                        box, screen = j["box"], Screen(d / "fb" / "Xvfb_screen0")
                        continue
                    jumps += 1
                    if j.get("again"):
                        again += 1
                    if not j["landed"]:
                        late += 1
                        bad.append((j, "did not land in 15 s"))
                    runs, stood = judge(j, readings)
                    wrong = [w for run in runs for w in run]
                    with open(logs / f"{case}-readings.txt", "a") as f:
                        print(f"RAW {j['i']}", " ".join(f"{w[0] - j['t0']:.0f}:{w[1]}{'g' if 'green' in w[2] else 'k' if 'black' in w[2] else 'x' if w[2] else ''}" for w in readings if w[0] >= j["t0"] - 100), file=f)
                    stands.append(stood)
                    if a.black:
                        black, wrong = black_and_wrong(runs)
                        if black:
                            blacks.append(black)
                        if black > a.black:
                            bad.append((j, f"black for {black:.0f} ms"))
                    if wrong:
                        what = "; ".join(f"{w[0] - j['t0']:.0f} ms picture {w[1]} {' '.join(w[2])}".strip() for w in wrong[:4])
                        bad.append((j, f"{len(wrong)} wrong readings: {what}"))
                    new = [w[0] - j["t0"] for w in readings if w[0] >= j["t0"] and abs(w[1] - j["to"] * FPS / 1000) <= 30]
                    if new:
                        first.append(new[0])
                        if not a.hand and j["kind"] in SINGLE:
                            far = j["to"] - j["from"]
                            took.setdefault(f"{'short' if abs(far) < 12000 else 'long'} {'on' if far > 0 else 'back'}", []).append(new[0])
                    readings = readings[-60:]
            if p.poll() is None:
                bad.append(({}, f"not done in {a.limit} s"))
            elif p.returncode:
                bad.append(({}, f"the window ended with {p.returncode}"))
    finally:
        if p:
            end(p.pid)
        for f in d.glob("gst-*.log"):
            shutil.copy(f, logs / f"{case}-{f.name}")
        # (made now: while the film jumps, nothing would be read meanwhile)
        for n, picture in rights:
            subprocess.run(["ffmpeg", "-v", "error", "-y", "-hwaccel", "none", "-ss", f"{picture / FPS:.3f}", "-i", str(film),
                            "-frames:v", "1", str(logs / f"{case}-{n}-right.png")], check=False)
        shutil.rmtree(d, ignore_errors=True)
    if jumps < a.jumps - 1:
        bad.append(({}, f"only {jumps} jumps seen"))
    first.sort()
    middle = f"{first[len(first) // 2]:.0f} ms" if first else "never"
    lines = [f"{'BAD' if bad else 'ok '} {case}: {jumps} jumps, {len(bad)} bad, {count} pictures read; the new picture after {middle} in the middle, the one before stood at most {max(stands, default=0):.0f} ms after landing{f'; encoded anew after its decoder stopped, {again} time' if again else ''}"]
    if again > 1:
        bad.append(({}, f"its decoder stopped {again} times"))
    refused = sum(g.read_text(errors="replace").count("Failed to decode frame") for g in logs.glob(f"{case}-gst-*.log"))
    if refused:
        bad.append(({}, f"its decoder refused {refused} pictures"))
        lines[0] = lines[0].replace("ok ", "BAD", 1)
    if a.black:
        lines.append(f"      black for a moment in {len(blacks)} of {jumps} jumps" + (f", {sorted(blacks)[len(blacks) // 2]:.0f} ms in the middle, {max(blacks):.0f} at the longest" if blacks else ""))
    if took:
        lines.append(f"      {times(took)}")
    # what was wrong before what was only black for long: eight are named
    for j, why in sorted(bad, key=lambda b: b[1].startswith("black for"))[:8]:
        lines.append(f"      jump {j['i']} (kind {j['kind']}), {j['from'] / 1000:.2f} to {j['to'] / 1000:.2f}, landed after {(j['landed'] or 0) - j['t0']:.0f} ms: {why}" if j else f"      {why}")
    lines.append("      decoded with {}; out came {}".format(*player(logs, case)))
    if right and shots:
        lines.append(f"      its wrong pictures: {logs}/{case}-1.png to -{shots}.png, the right ones beside them (-right.png)")
    print("\n".join(lines), flush=True)
    return not bad


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("app")
    ap.add_argument("cases", nargs="*")
    ap.add_argument("--jumps", type=int, default=200)
    ap.add_argument("--jobs", type=int, default=2)
    ap.add_argument("--gpu", action="store_true")
    ap.add_argument("--hand", action="store_true")
    ap.add_argument("--green", action="store_true")
    ap.add_argument("--edge", action="store_true", help="each jump goes a second past what is loaded, while the film loads")
    ap.add_argument("--black", type=int, default=0, metavar="MS", help="black for up to this long after a jump is told, and not bad")
    ap.add_argument("--keep")
    ap.add_argument("--limit", type=int, default=1200)
    a = ap.parse_args()
    if a.green:
        a.gpu = a.hand = True
        a.keep = a.keep or "green-pictures"
        a.cases = a.cases or GREEN
        if "--jumps" not in sys.argv:
            a.jumps = 60
        if not (a.app and os.path.exists("/dev/dri")):
            sys.exit("no graphics chip here to decode with (/dev/dri)")
    root = pathlib.Path(tempfile.mkdtemp(prefix="commonty-jumps-"))
    logs = pathlib.Path(a.keep).resolve() if a.keep else root / "logs"
    logs.mkdir(parents=True, exist_ok=True)
    app = pathlib.Path(a.app).resolve()

    # ended from outside: its windows and files go too
    def ended(*_):
        for pid in list(running):
            end(pid)
        shutil.rmtree(root, ignore_errors=True)
        os._exit(1)
    signal.signal(signal.SIGTERM, ended)
    signal.signal(signal.SIGINT, ended)
    try:
        with concurrent.futures.ThreadPoolExecutor(a.jobs) as pool:
            good = list(pool.map(lambda c: one(app, c, a, root, logs), a.cases or CASES))
    finally:
        shutil.rmtree(root, ignore_errors=True)
    sys.exit(0 if all(good) else 1)


if __name__ == "__main__":
    main()
