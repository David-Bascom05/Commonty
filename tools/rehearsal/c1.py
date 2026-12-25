# control: nothing updated at all, a device six days away adds a photo
from update import *
import update
update.USERS = sys.argv[1]
import reh
reh.setup()
s = reh.load(); s.setdefault("app", {})
v = sys.argv[2]
if v == "new":
    reh.storage(s, "new", limits=False); reh.mail(s, "new")
    for b in ("box1", "box2", "box3"): reh.box(s, b, "new")
    reh.mailbox(s, "new")
    for w in ("laptop", "desktop", "ann"): s["app"][w] = "new"
    reh.save(s)
def add(w, tag):
    pic = W / f"c-{tag}.jpg"; pic.write_bytes((MEDIA / f"p{len(tag)}.jpg").read_bytes() + tag.encode())
    r = op(s, w, "photos-add", files=[str(pic)]); print(tag, w, r["ok"], str(r["out"])[:300])
    st = op(s, w, "status"); print("  ", str(st["out"])[:200])
def look(t):
    for w in ("laptop", "desktop"):
        out = apps(s, w, ["photos", {"do": "refresh"}], ["photos", {"do": "summary"}])
        r = op(s, w, "list")
        print(t, w, out[1], "records", len([n for n in r["out"] if n.startswith("photos/e/")]), flush=True)
add("laptop", "a"); add("desktop", "bb"); settle(s, ("laptop", "desktop")); look("before")
(W / "faketime").write_text("+6d")
for b, x in list(s["boxes"].items()): reh.box(s, b, x["version"])
reh.mailbox(s, v); reh.save(s)
add("desktop", "ccc"); add("desktop", "dddd"); look("after add")
settle(s, ("desktop", "laptop")); settle(s, ("desktop", "laptop")); look("after syncs")
