#!/usr/bin/env python3
"""Makes photos.tsv, the openly licensed photos of the preview's world: run by
hand when the list is to change, never by the preview itself (world.py).

  list.py coco|nasa <cache folder> <most> [<coco's instances_val2017.json>]

Each line: source, where its bytes are, the first 32 digits of their SHA-256,
licence, who made it, when it was taken, latitude, longitude, who is on it.
Only CC BY, CC BY-SA and the public domain are taken."""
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


WHERE = {"coco": lambda k: "http://images.cocodataset.org/val2017/" + k,
         "nasa": lambda k: "https://images-assets.nasa.gov/image/{0}/{0}~medium.jpg".format(urllib.parse.quote(k))}


def main():
    source, cache, most = sys.argv[1], sys.argv[2], int(sys.argv[3])
    os.makedirs(cache, exist_ok=True)
    found = nasa(most) if source == "nasa" else coco(most, sys.argv[4])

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

    with cf.ThreadPoolExecutor(12) as ex:
        for line in ex.map(one, list(found)):
            if line:
                print(line, flush=True)


main()
