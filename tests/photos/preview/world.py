#!/usr/bin/env python3
"""The preview's made-up library (app/tauri/src/preview.rs): about 3,000
photos in <folder>/world, with world.json saying what each is.

  world.py <COMMONTY_PREVIEW_HOME> [<how many, for a quick look>]

The openly licensed photos in photos.tsv are fetched and checked by their
hash; the rest is made here: shots taken in a row, screenshots, an edited copy
of some, and of some a motion photo, a HEIC or a raw file (DNG) in its place. Dates, places and captions are made up, but for the dates of NASA's.
Needs Pillow, numpy, ffmpeg and heif-enc; after it nothing needs a network."""
import concurrent.futures as cf
import hashlib
import io
import json
import os
import random
import struct
import subprocess
import sys
import tempfile
import time
import urllib.parse
import urllib.request
from datetime import datetime, timedelta, timezone

import numpy as np
from PIL import Image, ImageDraw, ImageEnhance, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
FONT = os.environ.get("PREVIEW_FONT") or os.path.join(HERE, "../../../core/fonts/files/Heebo.ttf")
WHERE = {
    "coco": lambda k: "http://images.cocodataset.org/val2017/" + k,
    "nasa": lambda k: "https://images-assets.nasa.gov/image/{0}/{0}~medium.jpg".format(urllib.parse.quote(k)),
}
# trips and the days at home: name, latitude, longitude, first day, days
TRIPS = [
    ("Lisbon", 38.711, -9.139, "2019-05-03", 6), ("", 52.376, 4.9, "2019-08-10", 40), ("Christmas 2019", 52.37, 4.89, "2019-12-22", 6),
    ("", 52.38, 4.91, "2020-04-01", 90), ("The lake", 46.01, 8.96, "2020-07-18", 9), ("", 52.37, 4.9, "2020-10-01", 60),
    ("Scotland", 57.12, -5.9, "2021-06-12", 8), ("", 52.37, 4.9, "2021-09-01", 100), ("Kyoto", 35.011, 135.768, "2022-04-02", 11),
    ("", 52.38, 4.89, "2022-06-15", 80), ("New York", 40.73, -73.99, "2022-10-08", 6), ("", 52.37, 4.9, "2023-01-10", 90),
    ("Iceland", 64.14, -21.94, "2023-07-01", 9), ("", 52.37, 4.91, "2023-09-15", 90), ("Cape Town", -33.93, 18.42, "2024-02-10", 12),
    ("", 52.37, 4.9, "2024-05-01", 90), ("Brittany", 48.65, -2.02, "2024-08-03", 14), ("", 52.37, 4.9, "2025-01-05", 120),
    ("Vienna", 48.208, 16.372, "2025-05-29", 4), ("", 52.38, 4.9, "2025-09-01", 90), ("Norway", 60.39, 5.32, "2026-06-20", 10), ("", 52.37, 4.9, "2026-08-15", 130),
]
CAMERAS = [("Google", "Pixel 8"), ("Google", "Pixel 8"), ("Google", "Pixel 5"), ("FUJIFILM", "X-T4")]
CAPTIONS = ["Finally here", "The best one of the day", "Look at the light", "Too early", "Again, next year", "Lunch", "Ours for a week"]
EDITS = [{"saturation": -1, "contrast": 0.15}, {"warmth": 0.35, "brightness": 0.08}, {"crop": {"x": 0.1, "y": 0.1, "w": 0.7, "h": 0.7}}, {"filter": {"name": "Noir", "strength": 1}}, {"turns": 1}]


def fetched(line, cache):
    source, key, want = line[:3]
    at = os.path.join(cache, want)
    if os.path.exists(at):
        return at
    for n in range(4):
        try:
            with urllib.request.urlopen(urllib.request.Request(WHERE[source](key), headers={"User-Agent": "photo-preview-script/1.0"}), timeout=30) as r:
                b = r.read()
            if hashlib.sha256(b).hexdigest()[:32] != want:
                print(f"not the photo it was, left out: {key}", file=sys.stderr)
                return None
            with open(at + ".part", "wb") as f:
                f.write(b)
            os.replace(at + ".part", at)
            return at
        except OSError as e:
            if n == 3:
                print(f"not fetched: {key}: {e}", file=sys.stderr)
                return None
            time.sleep(2 * (n + 1))


def exif(when, place=None, camera=None):
    x = Image.Exif()
    said = when.strftime("%Y:%m:%d %H:%M:%S")
    x[0x0132] = said
    if camera:
        x[0x010F], x[0x0110] = camera
    sub = x.get_ifd(0x8769)
    sub[0x9003] = sub[0x9004] = said
    sub[0x9011] = "+00:00"
    if place:
        def dms(v):
            v = abs(v)
            return (int(v), int(v * 60) % 60, round(v * 3600 % 60, 2))
        gps = x.get_ifd(0x8825)
        gps[1], gps[2], gps[3], gps[4] = "N" if place[0] >= 0 else "S", dms(place[0]), "E" if place[1] >= 0 else "W", dms(place[1])
    return x.tobytes()


def with_exif(jpeg, block):
    """The photo's own bytes with our EXIF in place of its own"""
    out, i = [b"\xff\xd8", b"\xff\xe1" + struct.pack(">H", len(block) + 2) + block], 2
    while jpeg[i:i + 1] == b"\xff" and jpeg[i + 1] != 0xDA:
        n = struct.unpack(">H", jpeg[i + 2:i + 4])[0]
        if jpeg[i + 1] != 0xE1:
            out.append(jpeg[i:i + 2 + n])
        i += 2 + n
    return b"".join(out) + jpeg[i:]


def shot(im, r):
    """The same again a moment later: the hand moved, the light a little else"""
    w, h = im.size
    m = 0.03
    x, y = r.uniform(0, m) * w, r.uniform(0, m) * h
    im = im.rotate(r.uniform(-0.8, 0.8), Image.BICUBIC).crop((int(x + w * 0.015), int(y + h * 0.015), int(x + w * (0.985 - m)), int(y + h * (0.985 - m))))
    return ImageEnhance.Brightness(im).enhance(r.uniform(0.93, 1.07))


def motion(jpeg):
    """A motion photo, as Google's camera keeps one: the film behind the
    picture, here a slow move into it"""
    with tempfile.TemporaryDirectory() as t:
        still, film = os.path.join(t, "a.jpg"), os.path.join(t, "a.mp4")
        with open(still, "wb") as f:
            f.write(jpeg)
        w, h = (n // 2 * 2 for n in Image.open(still).size)
        move = f"scale={w * 3}:{h * 3},zoompan=z='1+on/240':x='iw/2-iw/zoom/2':y='ih/2-ih/zoom/2':d=48:s={w}x{h}:fps=24,format=yuv420p"
        subprocess.run(["ffmpeg", "-v", "error", "-i", still, "-vf", move, "-frames:v", "48", "-c:v", "libx264", "-crf", "26", "-movflags", "+faststart", film], check=True, timeout=120)
        with open(film, "rb") as f:
            film = f.read()
    said = b"http://ns.adobe.com/xap/1.0/\0" + (
        '<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" '
        'xmlns:Camera="http://ns.google.com/photos/1.0/camera/" xmlns:Container="http://ns.google.com/photos/1.0/container/" xmlns:Item="http://ns.google.com/photos/1.0/container/item/" '
        'Camera:MotionPhoto="1" Camera:MotionPhotoVersion="1" Camera:MotionPhotoPresentationTimestampUs="1000000"><Container:Directory><rdf:Seq>'
        '<rdf:li rdf:parseType="Resource"><Container:Item Item:Mime="image/jpeg" Item:Semantic="Primary" Item:Length="0" Item:Padding="0"/></rdf:li>'
        f'<rdf:li rdf:parseType="Resource"><Container:Item Item:Mime="video/mp4" Item:Semantic="MotionPhoto" Item:Length="{len(film)}" Item:Padding="0"/></rdf:li>'
        "</rdf:Seq></Container:Directory></rdf:Description></rdf:RDF></x:xmpmeta>"
    ).encode()
    return jpeg[:2] + b"\xff\xe1" + struct.pack(">H", len(said) + 2) + said + jpeg[2:] + film


def heic(jpeg):
    with tempfile.TemporaryDirectory() as t:
        a, b = os.path.join(t, "a.jpg"), os.path.join(t, "a.heic")
        with open(a, "wb") as f:
            f.write(jpeg)
        subprocess.run(["heif-enc", "-q", "60", "-o", b, a], check=True, timeout=120, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        with open(b, "rb") as f:
            return f.read()


def raw(jpeg, when):
    """A raw file (DNG) as a made-up camera's sensor would have seen the
    photo: one colour at each place, and the camera's own picture in it"""
    im = Image.open(io.BytesIO(jpeg)).convert("RGB")
    w, h = (n // 2 * 2 for n in im.size)
    v = np.asarray(im)[:h, :w].astype(np.float64) / 255
    v = np.where(v <= 0.04045, v / 12.92, ((v + 0.055) / 1.055) ** 2.4)
    weak, black, white = (0.5, 1.0, 0.625), 512, 16383
    sees = np.empty((h, w))
    for y, x, c in [(0, 0, 0), (0, 1, 1), (1, 0, 1), (1, 1, 2)]:
        sees[y::2, x::2] = v[y::2, x::2, c] * weak[c]
    sees = (sees * (white - black) + black).round().astype("<u2").tobytes()
    short, long = (lambda *n: struct.pack(f"<{len(n)}H", *n)), (lambda *n: struct.pack(f"<{len(n)}I", *n))
    ratio = lambda *n: b"".join(struct.pack("<ii", round(x * 10000), 10000) for x in n)
    text = lambda t: t.encode() + b"\0"
    # from XYZ to linear sRGB (IEC 61966-2-1), then to the sensor
    matrix = [n * weak[i] for i, row in enumerate([(3.2406, -1.5372, -0.4986), (-0.9689, 1.8758, 0.0415), (0.0557, -0.2040, 1.0570)]) for n in row]

    def ifd(at, tags):
        """A list of tags at `at`: (number, kind, how many, the value)"""
        head, more, end = struct.pack("<H", len(tags)), b"", at + 2 + len(tags) * 12 + 4
        for tag, kind, n, value in sorted(tags):
            if len(value) > 4:
                value, more = long(end + len(more)), more + value + b"\0" * (len(value) % 2)
            head += struct.pack("<HHI", tag, kind, n) + value.ljust(4, b"\0")
        return head + long(0) + more

    said = text(f"{when:%Y:%m:%d %H:%M:%S}")
    camera = ifd(8, [(0x9003, 2, 20, said), (0x9004, 2, 20, said)])
    shown = 8 + len(camera)
    size = len(ifd(shown, [(259, 3, 1, short(6)), (513, 4, 1, long(0)), (514, 4, 1, long(0))]))
    picture = ifd(shown, [(259, 3, 1, short(6)), (513, 4, 1, long(shown + size)), (514, 4, 1, long(len(jpeg)))]) + jpeg + b"\0" * (len(jpeg) % 2)
    first = shown + len(picture)
    tags = lambda strip: [
        (254, 4, 1, long(0)), (256, 4, 1, long(w)), (257, 4, 1, long(h)), (258, 3, 1, short(16)), (259, 3, 1, short(1)), (262, 3, 1, short(32803)),
        (271, 2, 8, text("Made up")), (272, 2, 7, text("Camera")), (273, 4, 1, long(strip)), (274, 3, 1, short(1)), (277, 3, 1, short(1)), (278, 4, 1, long(h)),
        (279, 4, 1, long(w * h * 2)), (306, 2, 20, said), (330, 4, 1, long(shown)), (33421, 3, 2, short(2, 2)), (33422, 1, 4, bytes([0, 1, 1, 2])), (34665, 4, 1, long(8)),
        (50706, 1, 4, bytes([1, 4, 0, 0])), (50708, 2, 7, text("Camera")), (50714, 3, 1, short(black)), (50717, 3, 1, short(white)),
        (50721, 10, 9, ratio(*matrix)), (50728, 5, 3, ratio(*weak)), (50778, 3, 1, short(21)),
    ]
    strip = first + len(ifd(first, tags(0)))
    return b"II*\0" + long(first) + camera + picture + ifd(first, tags(strip)) + sees


def as_kind(kind, jpeg, when):
    return motion(jpeg) if kind == "motion" else heic(jpeg) if kind == "heic" else raw(jpeg, when)


def screenshot(r):
    """A made-up screen of a phone: a talk, a list or a ticket"""
    im = Image.new("RGB", (1080, 2340), "#ffffff")
    d = ImageDraw.Draw(im)
    f = lambda n: ImageFont.truetype(FONT, n)
    d.text((60, 40), f"{r.randrange(7, 23)}:{r.randrange(10, 60)}", fill="#222", font=f(40))
    kind = r.choice(["talk", "list", "ticket"])
    if kind == "talk":
        d.text((60, 150), r.choice(["Ada", "Book club", "Milo", "The neighbours"]), fill="#111", font=f(60))
        y = 300
        for _ in range(r.randrange(5, 10)):
            s = r.choice(["Are we still on for Sunday?", "Yes! Ten o'clock", "I'll bring bread", "Look what I found", "Ha, perfect", "Train is late again", "See you there", "Who has the key?"])
            own, w = r.random() < 0.5, int(d.textlength(s, font=f(44))) + 80
            x = 1020 - w if own else 60
            d.rounded_rectangle((x, y, x + w, y + 110), 50, fill="#cfe6d8" if own else "#eeeeee")
            d.text((x + 40, y + 24), s, fill="#111", font=f(44))
            y += 150
    elif kind == "list":
        d.text((60, 150), r.choice(["Groceries", "To pack", "Recipe: flat bread"]), fill="#111", font=f(64))
        for i, s in enumerate(r.sample(["Flour", "Olive oil", "Lemons", "Salt", "Coffee", "Rice", "Socks", "Charger", "Passport", "Sun cream", "Onions"], 8)):
            d.rectangle((60, 330 + i * 130, 110, 380 + i * 130), outline="#555", width=5)
            d.text((150, 322 + i * 130), s, fill="#222", font=f(48))
    else:
        d.rounded_rectangle((60, 260, 1020, 1700), 40, fill="#24506b")
        d.text((120, 320), r.choice(["Night train", "Museum of Maps", "Ferry", "Open-air cinema"]), fill="#fff", font=f(70))
        d.text((120, 440), f"Coach {r.randrange(1, 12)}   Seat {r.randrange(1, 90)}", fill="#cde", font=f(50))
        for x in range(24):
            for y in range(24):
                if r.random() < 0.5:
                    d.rectangle((240 + x * 25, 700 + y * 25, 264 + x * 25, 724 + y * 25), fill="#fff")
    out = io.BytesIO()
    im.save(out, "PNG")
    return out.getvalue()


def made(job):
    """One photo of the library: written, and its line of world.json"""
    at, world, cache_file, block, seed, item = job
    kind = item.pop("kind", None)
    if cache_file is None:
        b = screenshot(random.Random(seed))
    elif seed is None:
        with open(cache_file, "rb") as f:
            b = with_exif(f.read(), block)
        if kind:
            b = as_kind(kind, b, datetime.fromtimestamp(item["taken"], timezone.utc))
    else:
        out = io.BytesIO()
        shot(Image.open(cache_file).convert("RGB"), random.Random(seed)).save(out, "JPEG", quality=88, exif=block)
        b = out.getvalue()
    with open(os.path.join(world, at), "wb") as f:
        f.write(b)
    return {"file": at, **item}


def main():
    home, most = os.path.abspath(sys.argv[1]), int(sys.argv[2]) if len(sys.argv) > 2 else None
    world, cache = os.path.join(home, "world"), os.path.join(home, "fetched")
    os.makedirs(world, exist_ok=True)
    os.makedirs(cache, exist_ok=True)
    with open(os.path.join(HERE, "photos.tsv"), encoding="utf-8") as f:
        lines = [l.rstrip("\n").split("\t") for l in f if not l.startswith("#")]
    r = random.Random(7)
    if most:
        r.shuffle(lines)
        lines = lines[:most]
    with cf.ThreadPoolExecutor(12) as ex:
        files = list(ex.map(lambda l: fetched(l, cache), lines))
    # and the days around today, of the years before: what memories are made of
    today = datetime.now(timezone.utc)
    trips = TRIPS + [("", 52.37, 4.9, f"{today - timedelta(days=round(365.25 * y) + 2):%Y-%m-%d}", 16) for y in range(1, 6)] * 2
    jobs, n = [], 0
    # of every so many photos one, each kind of its own (the rest stay as they were drawn)
    kinds = {5: "motion", 15: "heic", 25: "motion", 35: "raw"}
    utc = lambda s: datetime.fromisoformat(s).replace(tzinfo=timezone.utc)
    for line, file in zip(lines, files):
        source, _, h, _, _, said, lat, lon, _ = line
        if not file:
            continue
        item, place = {"albums": []}, None
        if source == "coco":
            name, lat, lon, first, days = r.choice(trips)
            when = utc(first) + timedelta(days=int(r.random() * days), hours=8 + r.random() * 13, seconds=r.randrange(60))
            place = (lat + r.gauss(0, 0.012), lon + r.gauss(0, 0.018)) if r.random() < 0.85 else None
            item["albums"] = [name] if name and r.random() < 0.8 else []
        else:
            when = utc(said) + (timedelta(hours=9 + r.random() * 8) if said.endswith("00:00") else timedelta(0))
            place = (float(lat), float(lon)) if lat and lon else None
            item["albums"] = ["Space"] if source == "nasa" else []
        for k, chance in [("favourite", 0.05), ("archived", 0.015), ("trashed", 0.01), ("hidden", 0.005)]:
            if r.random() < chance:
                item[k] = True
        if r.random() < 0.04:
            item["caption"] = r.choice(CAPTIONS)
        if r.random() < 0.02:
            item["edit"] = r.choice(EDITS)
        camera = r.choice(CAMERAS)
        for i in range(1 + (r.choice([1, 2, 3, 4]) if r.random() < 0.4 else 0)):
            t = when + timedelta(seconds=i * 2)
            own = item if i == 0 else {"albums": item["albums"]}
            kind = kinds.get(n % 50) if i == 0 and source == "coco" else None
            if kind:
                own = {**own, "kind": kind}
            end = {"motion": ".MP.jpg", "heic": ".heic", "raw": ".dng"}.get(kind, ".jpg")
            jobs.append((f"{t:%Y%m%d_%H%M%S}_{h[:6]}{i or ''}{end}", world, file, exif(t, place, camera), None if i == 0 else n * 10 + i, {**own, "taken": int(t.timestamp())}))
        n += 1
    for i in range(160 if not most else most // 12):
        t = utc("2022-01-01") + timedelta(days=r.random() * 1800)
        jobs.append((f"Screenshot_{t:%Y%m%d-%H%M%S}.png", world, None, None, i, {"albums": [], "taken": int(t.timestamp())}))
    # the newest first, so that the top of the library is there at once
    jobs.sort(key=lambda j: -j[5]["taken"])
    with cf.ProcessPoolExecutor() as ex:
        items = list(ex.map(made, jobs, chunksize=8))
    with open(os.path.join(world, "world.json.part"), "w", encoding="utf-8") as f:
        json.dump(items, f)
    os.replace(os.path.join(world, "world.json.part"), os.path.join(world, "world.json"))
    print(f"{len(items)} photos in {world}")


if __name__ == "__main__":
    main()
