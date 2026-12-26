import re, sys, glob, os
import numpy as np
from PIL import Image
ours, ref = sys.argv[1], sys.argv[2]
def key(p):
    m = re.match(r"(.*)-0*(\d+)\.png$", os.path.basename(p)); return (m.group(1), int(m.group(2)))
O = {key(p): p for p in glob.glob(ours + "/*.png")}
R = {key(p): p for p in glob.glob(ref + "/*.png")}
def small(img):
    a = np.asarray(img.convert("L"), dtype=np.float32)
    h, w = a.shape; h4, w4 = h // 4 * 4, w // 4 * 4
    return a[:h4, :w4].reshape(h4 // 4, 4, w4 // 4, 4).mean(axis=(1, 3))
rows = []
for k in sorted(R):
    if k not in O: rows.append((k, "missing", 1.0, 0)); continue
    a, b = Image.open(O[k]), Image.open(R[k])
    if abs(a.size[0] - b.size[0]) > 2 or abs(a.size[1] - b.size[1]) > 2:
        rows.append((k, f"size {a.size} vs {b.size}", 1.0, 0)); continue
    w, h = min(a.size[0], b.size[0]), min(a.size[1], b.size[1])
    sa, sb = small(a.crop((0, 0, w, h))), small(b.crop((0, 0, w, h)))
    d = np.abs(sa - sb)
    bad = float((d > 40).mean())
    ink_o, ink_r = float((255 - sa).sum()), float((255 - sb).sum())
    ratio = ink_o / ink_r if ink_r else (1.0 if ink_o == 0 else 9.9)
    rows.append((k, "ok" if bad < 0.02 else "WRONG", bad, ratio))
good = sum(1 for r in rows if r[1] == "ok")
print(f"{good}/{len(rows)} pages right ({100*good/len(rows):.0f}%)")
for k, s, bad, ratio in sorted(rows, key=lambda r: -r[2]):
    if s != "ok": print(f"{k[0]}-{k[1]:03d}  {s}  bad={bad:.3f} ink_ratio={ratio:.2f}")
