# The look at bar-end.html's scroll bar, for bar-end.sh.
#   bar-end.py <picture> <what the page said>
import json
import sys

from PIL import Image

said = json.loads(open(sys.argv[2]).read().removeprefix("ready "))
im = Image.open(sys.argv[1]).convert("L")
wide, high = im.size
if (wide, high) != (said["wide"], said["high"]):
    sys.exit(f"the picture is {wide} x {high}, the page {said['wide']} x {said['high']}")
x = wide - 6
column = [im.getpixel((x, y)) < 200 for y in range(high)]
thumbs = [y for y in range(high) if column[y] and not (y and column[y - 1])]
end = max((y + 1 for y in range(high) if column[y]), default=0)
bad = []
if said["bar"] != 12:
    bad.append(f"the bar is {said['bar']} px wide: not the one drawn by the kit")
if len(thumbs) != 1:
    bad.append(f"the bar's thumb is drawn {len(thumbs)} times, at {thumbs}")
if not high - said["end"] - 8 <= end <= high - said["end"]:
    bad.append(f"the thumb ends at {end}, the track at {high - said['end']}")
# everything in the page styled again takes `all`; a move stays far from it
if said["move"] > said["all"] / 4:
    bad.append(f"moving the bar's end takes {said['move']} ms, styling the whole page {said['all']} ms")
print("\n".join(bad) or f"the bar ends at {end} of {high}, drawn once; a move takes {said['move']} ms, the whole page {said['all']} ms")
sys.exit(bool(bad))
