# a mixed fleet repairing: one box loses every piece; does it get them back, and does every file open with any one box off
from update import *
import update, shutil, signal, subprocess
update.USERS = "new"
import reh
MIX = sys.argv[1:4]      # versions of box1..3
def pieces(b): return sum(1 for p in (W / b / "data").rglob("*") if p.is_file() and "pieces" in p.parts)
reh.setup()
s = reh.load(); s.setdefault("app", {})
for b, v in zip(("box1", "box2", "box3"), MIX):
    reh.box(s, b, v)
reh.mailbox(s, MIX[0]); reh.save(s)
for t in ("s0", "s1", "s2", "s3"): make(s, "laptop", t, mail=False)
settle(s, ("laptop",))
time.sleep(70)
def count(t): say(t, {b: pieces(b) for b in ("box1", "box2", "box3")})
count(f"{MIX}: pieces before")
for victim in ("box2",):
    reh.stop(s, victim, signal.SIGKILL)
    n = 0
    for p in (W / victim / "data").rglob("pieces"):
        shutil.rmtree(p); p.mkdir(); n += 1
    reh.box(s, victim, s["boxes"][victim]["version"]); reh.save(s)
    count(f"{victim} ({MIX[int(victim[-1])-1]}) lost its pieces")
    for i in range(2):
        time.sleep(60)
        count(f"  after {i+1} min")
    d = data()
    for off in ("box1", "box2", "box3"):
        reh.stop(s, off, signal.SIGKILL)
        cache = W / "devices/laptop/commonty/cache"; shutil.rmtree(cache, ignore_errors=True); cache.mkdir(exist_ok=True)
        bad = []
        for name, text in d["files"].items():
            r = op(s, "laptop", "get", name=name)
            if not r["ok"] or r["out"] != text: bad.append(name)
        say(f"  with {off} off: {len(d['files']) - len(bad)} of {len(d['files'])} files open" + (f", not {bad}" if bad else ""))
        reh.box(s, off, s["boxes"][off]["version"]); reh.save(s)
