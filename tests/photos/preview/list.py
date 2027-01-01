#!/usr/bin/env python3
"""Makes photos.tsv, the openly licensed photos of the preview's world: run by
hand when the list is to change, never by the preview itself (world.py).

  list.py commons|coco|nasa <cache folder> <most> [<coco's instances_val2017.json>]

Each line: source, where its bytes are, the first 32 digits of their SHA-256,
licence, who made it, when it was taken, latitude, longitude, who is on it.
Only CC0, CC BY, CC BY-SA and the public domain are taken."""
import concurrent.futures as cf
import hashlib
import html
import json
import os
import random
import re
import sys
import time
import urllib.parse
import urllib.request

AGENT = {"User-Agent": "photo-preview-script/1.0"}
OPEN = re.compile(r"^(cc0|public domain|pd|cc by(-sa)? \d)", re.I)
# places a family might have gone to, and things it might have pointed a camera at
PLACES = ["Lisbon", "Kyoto", "Boston", "Iceland", "Zürich", "Prague", "Scotland", "Brittany", "Norway", "Vienna", "Cape Town", "New Zealand", "Venice", "Hamburg", "California", "Taiwan"]
THINGS = ["cats", "dogs", "birds", "flowers", "food", "beaches", "mountains", "sunsets", "bridges", "trains", "markets", "gardens"]


def get(url, tries=6):
    for n in range(tries):
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers=AGENT), timeout=20) as r:
                return r.read()
        except Exception as e:
            if n + 1 == tries:
                raise
            time.sleep(2 * (n + 1))


def plain(s, most=60):
    return " ".join(html.unescape(re.sub(r"<[^>]+>", " ", s or "")).split())[:most]


def commons(most):
    """Quality images, by search, with the date and place their files say"""
    ask, seen = [], set()
    for what, n in [(f'"{p}"', 90) for p in PLACES] + [(t, 30) for t in THINGS]:
        q = {"action": "query", "format": "json", "generator": "search", "gsrnamespace": 6, "gsrlimit": 50, "prop": "imageinfo", "iiprop": "url|extmetadata|mime|size",
             "iiurlwidth": 1280, "gsrsearch": f'incategory:"Quality images" filetype:bitmap {what}'}
        ask.append((q, n))

    def one(a):
        q, n = a
        out, more = [], {}
        while len(out) < n:
            for turn in range(6):
                try:
                    r = json.loads(get("https://commons.wikimedia.org/w/api.php?" + urllib.parse.urlencode({**q, **more})))
                except Exception as e:
                    r = {"error": str(e)}
                # its search asks us to come back when it is busy
                if "error" not in r:
                    break
                time.sleep(4 * (turn + 1))
            if "error" in r:
                print("commons:", q["gsrsearch"], r["error"], file=sys.stderr)
                break
            for p in (r.get("query", {}).get("pages", {}) or {}).values():
                i = (p.get("imageinfo") or [{}])[0]
                m = {k: v.get("value", "") for k, v in (i.get("extmetadata") or {}).items()}
                lic = plain(str(m.get("LicenseShortName", "")))
                when = re.match(r"(\d{4})-(\d\d)-(\d\d)[ T](\d\d):(\d\d)", plain(str(m.get("DateTimeOriginal", ""))))
                if i.get("mime") != "image/jpeg" or not OPEN.match(lic) or not when or i.get("width", 0) < 1280 or max(i["width"], i["height"]) > 3.2 * min(i["width"], i["height"]):
                    continue
                out.append(("commons", i["thumburl"].split("?")[0].replace("https://upload.wikimedia.org/wikipedia/commons/", ""), lic, plain(m.get("Artist")), when.group(0)[:16].replace(" ", "T"),
                            str(m.get("GPSLatitude", ""))[:9], str(m.get("GPSLongitude", ""))[:9], ""))
            more = r.get("continue")
            if not more:
                break
        return out[:n]

    with cf.ThreadPoolExecutor(1) as ex:
        for part in ex.map(one, ask):
            for x in part:
                if x[1] not in seen:
                    seen.add(x[1])
                    yield x
                    most -= 1
                    if not most:
                        return


def coco(most, listed):
    d = json.load(open(listed))
    names = {1: None, 2: None, 3: None, 4: "CC BY 2.0", 5: "CC BY-SA 2.0", 6: None, 7: "public domain", 8: "public domain"}
    some = [i for i in d["images"] if names.get(i["license"])]
    random.Random(7).shuffle(some)
    for i in some[:most]:
        yield ("coco", i["file_name"], names[i["license"]], i["flickr_url"].replace("http://", "").split("/")[-1], "", "", "", "")


def nasa(most):
    """NASA's own pictures of a few of its astronauts: the public domain, and the same people again and again"""
    for who in ["Christina Koch", "Victor Glover", "Jessica Meir", "Reid Wiseman", "Anne McClain", "Frank Rubio"]:
        r = json.loads(get("https://images-api.nasa.gov/search?" + urllib.parse.urlencode({"q": who, "media_type": "image", "page_size": 60})))
        n = 0
        for i in r["collection"]["items"]:
            d = i["data"][0]
            # NASA's alone: some pictures there are others'
            if who.split()[-1] not in d.get("title", "") + d.get("description", "") or d.get("photographer", "").lower().startswith(("getty", "ap ")) or "copyright" in d.get("description", "").lower():
                continue
            yield ("nasa", d["nasa_id"], "public domain", plain("NASA " + d.get("photographer", "")), d["date_created"][:16], "", "", who)
            n += 1
            if n * 6 >= most:
                break


WHERE = {"commons": lambda k: "https://upload.wikimedia.org/wikipedia/commons/" + k, "coco": lambda k: "http://images.cocodataset.org/val2017/" + k,
         "nasa": lambda k: "https://images-assets.nasa.gov/image/{0}/{0}~medium.jpg".format(urllib.parse.quote(k))}


def main():
    source, cache, most = sys.argv[1], sys.argv[2], int(sys.argv[3])
    os.makedirs(cache, exist_ok=True)
    found = {"commons": commons, "nasa": nasa}[source](most) if source != "coco" else coco(most, sys.argv[4])

    def one(x):
        try:
            b = get(WHERE[source](x[1]))
            if not b.startswith(b"\xff\xd8"):
                return None
            h = hashlib.sha256(b).hexdigest()[:32]
            with open(os.path.join(cache, h), "wb") as f:
                f.write(b)
            return "\t".join((x[0], x[1], h, *x[2:]))
        except Exception as e:
            print(f"{x[1]}: {e}", file=sys.stderr)

    with cf.ThreadPoolExecutor(2 if source == "commons" else 12) as ex:
        for line in ex.map(one, list(found)):
            if line:
                print(line, flush=True)


main()
