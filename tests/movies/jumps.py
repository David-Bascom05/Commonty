#!/usr/bin/env python3
"""Jumps in the Movies player, seen on the screen of the app's own window.

For each kind of film (jump-film.sh), 200 jumps, near and far, on and back
(app/tauri/src/walk_jumps.js). The hidden display's memory is read about 60
times a second meanwhile: after every jump the picture is the one from before
it, or a whole one of the place jumped to. Never a green, broken, black or
foreign one, not for two readings in a row (one alone can be a picture the
window was half way through drawing). Each picture is also compared with the
same one decoded in software by ffmpeg.

Made-up films, a display of its own (Xvfb) and an empty home: nothing of the
person's is read or shown, nothing is heard, and all of it is deleted after.

  jumps.py <commonty-app, from "cargo build -p commonty-app"> [kind.way ...]

kinds as in jump-film.sh; ways: mp4 (played as it is), mkv (rewrapped),
converted (encoded again). With none named, all of CASES.
  --jumps 200   how many for each film (60 with --chip: three sizes)
  --jobs 2      windows at once
  --gpu         decoded and drawn by this computer's graphics chip where its
                drivers do it, as in a person's window; else all in software
  --hand        by the display's own keyboard and mouse (xdotool), as a person
                skips about: arrows tapped and held, the bar dragged and
                clicked, half of it while the film is paused
  --keep DIR    keeps the logs and a picture of each wrong moment there
  --size WxH    the films in this size (640x360); may be said more than once
  --chip        for a computer with a graphics chip: --gpu --hand, in 640x360,
                1920x1080 and 1920x804 (a chip pads the last two), one window at
                a time. Says of each film which decoder made its pictures, in
                which format and size, and which driver; a film the chip did not
                decode is NOT PROVEN, never ok. All of it is kept in ./jumps-chip
                too: report.txt, the logs, the wrong pictures and beside each
                the right one
"""
import argparse
import concurrent.futures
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
CASES = ["h264.mp4", "h264.mkv", "h264.converted", "h264-open.mp4", "h264-open.mkv", "hevc.mp4", "hevc.mkv",
         "hevc10-open.mp4", "hevc10-open.mkv", "hevc10-open.converted", "av1-10.mp4", "av1-10.mkv", "av1-10.converted"]
FPS = 24
# ms the picture from before a jump may stand after the player landed
LATE = 1000
FILM = (640, 360)
# the software decode each picture is compared with, this small
SMALL = (80, 45)
# how far a picture may be from it, of 255 in the middle of all spots: a whole
# one is 1 to 9 (other colour sums, a picture later), another place's 60 and more
UNLIKE = 24
# the walk's steps before the player that these runs do without
SKIP = ("Login,SecurityKey,Recovery,RecoveryShow,RecoveryCheck,RecoveryCheckWrong,Approve,ApproveOlder,ApproveCompare,TypeCode,TypedCode,Welcome,"
        "Scanned,ScannedCompare,Join,PickName,PinSix,PinShort,Home,Docs,MoviesRibbon,MoviesPlay,MoviesSeek,MoviesClose,MoviesImport,MoviesSlow,MoviesTmdb,MoviesOpenFails,MoviesEmpty,MoviesFull,MoviesUnread,"
        "MoviesFirstPaint,MoviesNoCaptions,MoviesSettings,MoviesSettingsBack,MoviesRemoved,MoviesRemoveUndone,MoviesRemovedAgain,MoviesTrash,MoviesTrashRestored,MoviesRestored")


# how far each picture read was from the software decode
FAR = []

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
    """Where a film of `size` is inside the video's box (contained in it), and
    how large one of the 640x360 it was drawn in is there."""
    x, y, w, h = box
    s = min(w / size[0], h / size[1])
    return x + (w - size[0] * s) / 2, y + (h - size[1] * s) / 2, size[0] * s / FILM[0], size[1] * s / FILM[1]


def right_ones(film):
    """Every picture of the film, decoded in software."""
    raw = subprocess.run(["ffmpeg", "-v", "error", "-hwaccel", "none", "-i", str(film), "-map", "0:v:0", "-fps_mode", "passthrough",
                          "-vf", f"setpts=N/{FPS}/TB,scale={SMALL[0]}:{SMALL[1]}:flags=area", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"], check=True, stdout=subprocess.PIPE).stdout
    n = SMALL[0] * SMALL[1] * 3
    return [raw[i:i + n] for i in range(0, len(raw), n)]


def read(screen, box, size, rights):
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
    where = [(x, y) for y in (40, 55, 70, 158, 175, 195, 215, 230) for x in range(130 if y < 80 else 20, 630, 24) if not 240 < x < 400]
    spots = [at(x, y) for x, y in where]
    far = 0
    if n < len(rights):
        right = rights[n]
        for (x, y), spot in zip(where, spots):
            i = (y * SMALL[1] // FILM[1] * SMALL[0] + x * SMALL[0] // FILM[0]) * 3
            far += sum(abs(c - d) for c, d in zip(spot, right[i:i + 3])) / 3
        far /= len(spots)
        FAR.append(far)
    for r, g, b in spots:
        green += g > r + 24 and g > b + 24
        dark += r + g + b < 36
    wrong = [w for w, is_so in (("green", green > 3), ("black", dark > len(spots) * 0.8), ("bars half way", half > 0), (f"unlike the software decode by {far:.0f}", far > UNLIKE)) if is_so]
    return n, wrong


def judge(jump, readings, before=()):
    """The readings during a jump that are neither from before it nor of its
    place, and how long after it landed the picture from before still stood
    (that is what a slow decoder shows; the jump is bad when it is LATE).
    `before`: where the film was in the 2.5 s before the jump, as `seen` says it."""
    until = jump["landed"] or jump["seen"][-1][0]
    out, run, stood = [], [], 0
    # what was on the screen when it began (the one before this jump may have
    # begun it: jumps come faster than a slow computer draws)
    was = next((n for when, n, wrong in reversed(readings) if when < jump["t0"] and not wrong), None)

    def ended():
        # the display's memory read while a picture is copied into it shows the
        # old one below the new; a broken picture stands far longer
        if len(run) > 1 and not (run[-1][0] - run[0][0] < 100 and all(w and all(x.startswith(("bars", "unlike")) for x in w) for _, _, w in run)):
            out.extend(run)
    for when, n, wrong in readings:
        if not jump["t0"] <= when <= jump["seen"][-1][0]:
            continue
        # where the film was in the last 0.4 s
        right = any(when - 400 <= t <= when + 120 and -10 <= n - at * FPS / 1000 <= 6 for t, at in jump["seen"])
        # or still a picture from before the jump, or of a place it went by
        # (one jump on another's heels), which played on for a moment
        if not right and (n == was or any(t <= until and -10 <= n - at * FPS / 1000 <= 12 for t, at in jump["seen"])
                          or any(-10 <= n - at * FPS / 1000 <= 6 for t, at in before)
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


def made_by(log):
    """Which decoder made the film's pictures, as GStreamer says it."""
    found = []
    for m in re.finditer(r"<([\w-]+)> setting caps (video/x-raw[^\n]*)", log.read_text(errors="replace")):
        # avdec_h264-0, vah264dec0
        name, caps = re.sub(r"-\d+$" if "-" in m[1] else r"\d+$", "", m[1]), m[2]
        get = lambda k: (re.search(rf"{k}=\([^)]*\)\"?([^,\";]+)", caps) or [None, "?"])[1].strip()
        memory = re.search(r"video/x-raw\(([^)]*)\)", caps)
        said = f"{name}, {get('drm-format') if 'drm-format' in caps else get('format')}, {get('width')}x{get('height')}, {memory[1] if memory else 'memory of the processor'}"
        if said not in found:
            found.append(said)
    return found


def chip_of(group):
    """The graphics devices and drivers the window's web process has open."""
    found = set()
    for p in pathlib.Path("/proc").iterdir():
        try:
            if not p.name.isdigit() or os.getsid(int(p.name)) != group or "WebKitWebPro" not in (p / "comm").read_text():
                continue
            found |= {t for t in (os.readlink(f) for f in (p / "fd").iterdir()) if t.startswith("/dev/dri/")}
            found |= {pathlib.Path(m).name for m in re.findall(r"\S*(?:_drv_video|_dri|libgallium|libvulkan_)\S*\.so\S*", (p / "maps").read_text())}
        except OSError:
            continue
    return sorted(found)


# decoders that do it in software, by their names' beginnings
SOFT = ("avdec", "openh264", "dav1d", "libde265", "av1dec", "vp", "x26")


def one(app, case, a, root, logs):
    case, size = case
    kind, way = case.rsplit(".", 1)
    if size != FILM:
        case += f"@{size[0]}x{size[1]}"
    d = root / case
    for sub in ("data", "config", "cache", "state", "run", "tmp", "etc", "fb"):
        (d / sub).mkdir(parents=True)
    (d / "run").chmod(0o700)
    film = d / f"Jump.Film.2020.{'mp4' if way == 'mp4' else 'mkv'}"
    subprocess.run(["bash", str(HERE / "jump-film.sh"), "ffmpeg", kind, str(film), f"{size[0]}:{size[1]}"], check=True)
    rights = right_ones(film)
    env = {k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DBUS_SESSION_BUS_ADDRESS")}
    env.update(HOME=str(d), XDG_DATA_HOME=str(d / "data"), XDG_CONFIG_HOME=str(d / "config"),
               XDG_CACHE_HOME=str(d / "cache"), XDG_STATE_HOME=str(d / "state"), XDG_RUNTIME_DIR=str(d / "run"),
               XDG_CONFIG_DIRS=str(d / "etc"), TMPDIR=str(d / "tmp"), GDK_BACKEND="x11", PULSE_SERVER="unix:/nonexistent",
               GST_PLUGIN_FEATURE_RANK="fakeaudiosink:MAX", WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS="1",
               WALK_MOVIE=str(film), WALK_JUMPS=str(a.jumps), WALK_SECTIONS="movies", WALK_SKIP=SKIP)
    # says which decoder it is and what it gives
    env.update(GST_DEBUG="videodecoder:5", GST_DEBUG_NO_COLOR="1")
    if way == "converted":
        env["WALK_MOVIE_CONVERT"] = "1"
    if a.hand:
        env["WALK_JUMPS_HAND"] = "1"
    if not a.gpu:
        env.update(LIBGL_ALWAYS_SOFTWARE="1", GALLIUM_DRIVER="llvmpipe")
    log = logs / f"{case}.log"
    bad, jumps, count, late, again, first, stands, p, chip, before = [], 0, 0, 0, 0, [], [], None, [], []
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
                    readings.append((now, *read(screen, box, size, rights)))
                    count += 1
                    # a wrong moment kept as it was seen
                    if readings[-1][2] and shots < 5 and len(readings) > 1 and readings[-2][2]:
                        shots += 1
                        screen.save(logs / f"{case}-{shots}.png")
                        if readings[-1][1] < len(rights):
                            subprocess.run(["ffmpeg", "-v", "error", "-y", "-hwaccel", "none", "-ss", f"{readings[-1][1] / FPS:.3f}", "-i", str(film),
                                            "-frames:v", "1", str(logs / f"{case}-{shots}-right.png")], check=False)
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
                        chip = chip_of(p.pid)
                        continue
                    jumps += 1
                    # the first jump's own beginning was not read: only the ones after
                    # it know what was on the screen before them
                    if jumps == 1:
                        before, readings = j["seen"], readings[-60:]
                        continue
                    if j.get("again"):
                        again += 1
                    if not j["landed"]:
                        late += 1
                        bad.append((j, "did not land in 15 s"))
                    wrong, stood = judge(j, readings, [s for s in before if s[0] > j["t0"] - 2500])
                    before = j["seen"]
                    stands.append(stood)
                    if wrong:
                        what = "; ".join(f"{w[0] - j['t0']:.0f} ms picture {w[1]} {' '.join(w[2])}".strip() for w in wrong[:4])
                        bad.append((j, f"{len(wrong)} wrong readings: {what}"))
                    new = [w[0] - j["t0"] for w in readings if w[0] >= j["t0"] and abs(w[1] - j["to"] * FPS / 1000) <= 30]
                    if new:
                        first.append(new[0])
                    readings = readings[-60:]
            if p.poll() is None:
                bad.append(({}, f"not done in {a.limit} s"))
            elif p.returncode:
                bad.append(({}, f"the window ended with {p.returncode}"))
    finally:
        if p:
            end(p.pid)
        shutil.rmtree(d, ignore_errors=True)
    if jumps < a.jumps - 1:
        bad.append(({}, f"only {jumps} jumps seen"))
    first.sort()
    middle = f"{first[len(first) // 2]:.0f} ms" if first else "never"
    lines = [f"{'BAD' if bad else 'ok '} {case}: {jumps} jumps, {len(bad)} bad, {count} pictures read; the new picture after {middle} in the middle, the one before stood at most {max(stands, default=0):.0f} ms after landing{f'; encoded anew after its decoder stopped, {again} time' if again else ''}"]
    by = made_by(log)
    soft = not by or any(b.startswith(SOFT) for b in by)
    lines.append(f"      decoded by {'; '.join(by) or 'nobody knows'}; drawn with {', '.join(chip) or 'no graphics device'}")
    if a.chip and soft:
        bad.append(({}, "NOT PROVEN: the graphics chip did not decode this film (all of it), so nothing is said about it"))
        lines[0] = lines[0].replace("ok ", "NOT PROVEN", 1)
    if again > 1:
        bad.append(({}, f"its decoder stopped {again} times"))
    for j, why in bad[:8]:
        lines.append(f"      jump {j['i']} (kind {j['kind']}), {j['from'] / 1000:.2f} to {j['to'] / 1000:.2f}, landed after {(j['landed'] or 0) - j['t0']:.0f} ms: {why}" if j else f"      {why}")
    print("\n".join(lines), flush=True)
    if a.keep:
        with open(logs / "report.txt", "a") as f:
            f.write("\n".join(lines) + "\n")
    return not bad


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("app")
    ap.add_argument("cases", nargs="*")
    ap.add_argument("--jumps", type=int)
    ap.add_argument("--jobs", type=int, default=2)
    ap.add_argument("--gpu", action="store_true")
    ap.add_argument("--hand", action="store_true")
    ap.add_argument("--keep")
    ap.add_argument("--size", action="append")
    ap.add_argument("--chip", action="store_true")
    ap.add_argument("--limit", type=int, default=1200)
    a = ap.parse_args()
    a.jumps = a.jumps or (60 if a.chip else 200)
    if a.chip:
        a.gpu = a.hand = True
        a.jobs, a.keep, a.size = 1, a.keep or "jumps-chip", a.size or ["640x360", "1920x1080", "1920x804"]
    sizes = [tuple(map(int, s.split("x"))) for s in a.size or ["640x360"]]
    missing = [t for t in ("ffmpeg", "xvfb-run", "Xvfb", "dbus-run-session", *(["xdotool"] if a.hand else [])) if not shutil.which(t)]
    if missing:
        sys.exit(f"needs {', '.join(missing)}")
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
            good = list(pool.map(lambda c: one(app, c, a, root, logs), [(c, s) for s in sizes for c in a.cases or CASES]))
        if FAR:
            FAR.sort()
            print(f"from the software decode: {FAR[len(FAR) // 2]:.0f} in the middle, {FAR[int(len(FAR) * 0.99)]:.0f} for 99 of 100 pictures")

    finally:
        shutil.rmtree(root, ignore_errors=True)
    sys.exit(0 if all(good) else 1)


if __name__ == "__main__":
    main()
