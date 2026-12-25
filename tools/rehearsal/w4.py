# the not-covered list: mail after six days with nothing updated; a large
# attachment seen by an old device; a public bucket
from update import *
import update, subprocess, time, os, base64, hashlib
update.USERS = "new"
import reh
reh.setup()
s = reh.load(); s.setdefault("app", {})
def mail(t):
    r = op(s, "laptop", "mail-send", to="ann@commonty.org", subject=t, body="x")
    say(f" mail {t}: " + ("sent" if r["ok"] else f"REFUSED {why(r)[:200]}"))
mail("before")
jump(s, "+6d"); mail("right after six days, nothing updated")
time.sleep(320); mail("320 s later")
time.sleep(320); mail("640 s later")

reh.storage(s, "new", limits=False); s["app"]["laptop"] = "new"; reh.save(s)
big = W / "big.bin"; big.write_bytes(os.urandom(60 * 1024 * 1024))
def pw(w, action, **k):
    r = op(s, w, "pw", action=action, **k)
    time.sleep(1)
    return r
def item(w):
    r = pw(w, {"do": "items"})
    return next((i for i in r["out"]["items"] if i.get("name") == "with-file"), None) if r["ok"] else None
def show(t, w, i):
    say(f" {t}: {w} ({s['app'].get(w, 'old')}) sees " + (json.dumps([(a.get('fileName'), a.get('size')) for a in i.get('attachments') or []]) if i else "NO ITEM"))
r = pw("laptop", {"do": "save", "item": {"type": 1, "name": "with-file", "login": {"username": "u", "password": "p"}}}); say(" save:", r["ok"], "" if r["ok"] else why(r))
i = item("laptop")
r = pw("laptop", {"do": "attachmentAdd", "id": i["id"], "name": "sixty.bin"}, file=str(big)); say(" 60 MB attached on new:", r["ok"], "" if r["ok"] else why(r)[:300])
settle(s, ("laptop", "desktop")); settle(s, ("laptop", "desktop"))
i = item("desktop"); show("after the add", "desktop", i)
def get(w, i, k):
    r = pw(w, {"do": "attachmentGet", "id": i["id"], "attachment": i["attachments"][k]["id"]})
    say(f" {w} ({s['app'].get(w, 'old')}) reads {i['attachments'][k]['fileName']}: " + (f"len {r['out']['len']} hash {r['out']['hash']}" if r["ok"] else f"FAILED {why(r)[:250]}"))
if i and i.get("attachments"): get("desktop", i, 0); get("laptop", item("laptop"), 0)
small = W / "small.bin"; small.write_bytes(b"small file " * 100)
if i:
    r = pw("desktop", {"do": "attachmentAdd", "id": i["id"], "name": "small.bin"}, file=str(small)); say(" old adds a small one to the same item:", r["ok"], "" if r["ok"] else why(r)[:300])
    r = pw("desktop", {"do": "save", "item": {**item("desktop"), "notes": "edited on old"}}); say(" old edits the item:", r["ok"], "" if r["ok"] else why(r)[:300])
    settle(s, ("desktop", "laptop")); settle(s, ("desktop", "laptop"))
    i = item("laptop"); show("after the old device's changes", "laptop", i)
    if i: 
        for k in range(len(i.get("attachments") or [])): get("laptop", i, k)

# a public bucket
os.environ["REH_SITE"] = "127.0.0.1:7200"
host = "files.example.test"
def bk(name, obj, make=False, text=None):
    return op(s, "laptop", "bucket", name=name, object=obj, make=make, put=text)
def publish():
    r = op(s, "laptop", "publish", name="site", host=host)
    say(f" publish: ok={r['ok']} " + (f"not_sent={r['out']['not_sent']}" if r["ok"] else why(r)[:300]))
    return r
def fetch(obj, t):
    o = subprocess.run(["curl", "-sS", "--noproxy", "*", "-m", "30", "-H", f"host: {host}", "-w", " %{http_code}", f"http://127.0.0.1:7200/{obj}"], capture_output=True, text=True, env={**os.environ, **reh.CLOCK})
    say(f" visitor {t}: {(o.stdout + o.stderr)[-200:]!r}")
r = bk("site", "one.txt", make=True, text="public one"); say(" bucket made:", r["ok"], str(r["out"])[-150:])
r = publish()
if r["ok"] and r["out"]["public"]:
    setup = r["out"]["public"]["site"]["setup"]
    admin = (W / "admin.pub").read_text().strip()
    cfg = {"listen": "127.0.0.1:7200", "users_url": "http://127.0.0.1:7001", "fleet": "05" * 32, "names_key": reh.pub(bytes([91] * 32).hex()), "admins": [admin],
           "lists": str(W / "lists"), "boxes": [b["spec"] for b in s["boxes"].values()], "sites": [setup]}
    (W / "lists").mkdir(exist_ok=True); (W / "bucket-box.json").write_text(json.dumps(cfg))
    reh.spawn(s, "bucketbox", [BIN["new"] / "commonty-bucket-box", W / "bucket-box.json"]); reh.save(s)
    time.sleep(5)
    publish(); time.sleep(5)
    fetch("one.txt", "with all three boxes old")
    for b in ("box1", "box2", "box3"): reh.box(s, b, "new")
    reh.save(s); time.sleep(12)
    fetch("one.txt", "with all three boxes new")

# the earlier run's setup: a second mail Worker started on the taken port
reh.mail(s, "new"); reh.save(s)
jump(s, "+12d"); time.sleep(20); mail("twelve days, a second mail start as the earlier run had it")
time.sleep(320); mail("the same, 320 s later")
