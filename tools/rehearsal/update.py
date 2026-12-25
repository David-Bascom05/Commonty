#!/usr/bin/env python3
"""From today's release to batch 7, stage by stage. update.py USERS STAGE..."""
import json, pathlib, shutil, signal, sys, time
sys.path.insert(0, str(pathlib.Path(__file__).parent))
import reh
from reh import W, R, BIN, dev

USERS = "new"
def users(s):
    reh.spawn(s, "users", [BIN[USERS] / "examples/reh_users", W / "admin.pub"])
    reh.wait_port(7001)
reh.users = users
DEVICES = ("laptop", "desktop", "away")
MEDIA = R / "media"

def data():
    p = W / "data.json"
    return json.loads(p.read_text()) if p.exists() else {"files": {}, "gone": [], "mail": [], "pages": {}, "photos": 0, "pw": [], "pwgone": [], "shared": {}, "repos": []}
def keep(d): (W / "data.json").write_text(json.dumps(d, indent=1))
def say(*a):
    line = " ".join(str(x) for x in a)[:700]
    print(line, flush=True)
    with (W / "update.txt").open("a") as f: f.write(line + "\n")

def op(s, who, what, **k):
    r = dev(s, who, what, **k)
    if r["ms"] > 8000: say(f"   slow: {who} {what} {r['ms'] / 1000:.0f} s")
    return r
def why(r):
    said = [l for l in r.get("said", []) if any(w in l.lower() for w in ("error", "fail", "refus", "not ", "cannot", "could"))
            and not l.startswith(("unlock", "test ", "pinned")) and "fetchers" not in l]
    return str(r["out"])[:200] + (" | " + " / ".join(said[-3:])[:250] if said else "")
def apps(s, who, *actions):
    r = op(s, who, "apps", actions=list(actions))
    return r["out"] if r["ok"] else [{"err": why(r)}] * len(actions)

def make(s, who, tag, mail=True):
    d, bad = data(), []
    def need(r, what):
        if not r["ok"]: bad.append(f"{what}: {why(r)}")
        return r["ok"]
    name, text = f"f-{tag}.txt", f"file of {tag} by {who}"
    if need(op(s, who, "put", name=name, text=text), "file save"):
        d["files"][name] = text
    if need(op(s, who, "put", name=f"big-{tag}.txt", text=("line of " + tag + "\n") * 6000), "big file save"):
        d["files"][f"big-{tag}.txt"] = ("line of " + tag + "\n") * 6000
    r = op(s, who, "sync")
    if need(r, "files send") and r["out"].get("waiting"): bad.append(f"files waiting: {r['out']['waiting']} | {why(r)}")
    lines = 1500
    md = f"# Big {tag}\n\n" + "\n\n".join(f"paragraph {i} of {tag}" for i in range(lines))
    out = apps(s, who, ["pages", {"do": "open"}], ["pages", {"do": "import", "section": "private", "markdown": md}])
    if "ok" in out[1]: d["pages"][tag] = {"id": out[1]["ok"]["id"], "last": f"paragraph {lines - 1} of {tag}", "n": lines}
    else: bad.append(f"page: {out[1]['err']}")
    n = d["photos"] % 6 + 1
    pic = W / f"pic-{d['photos']}.jpg"
    pic.write_bytes((MEDIA / f"p{n}.jpg").read_bytes() + tag.encode())
    r = op(s, who, "photos-add", files=[str(pic)])
    if need(r, "photo add"):
        if any("error" in x for x in r["out"]): bad.append(f"photo add: {r['out'][0]['error']}")
        else: d["photos"] += 1
    if need(op(s, who, "pw", setup=False, action={"do": "save", "item": {"type": 1, "name": f"pw-{tag}", "login": {"username": "u", "password": "secret-" + tag}}}), "password save"):
        d["pw"].append(f"pw-{tag}")
    op(s, who, "set", name="space", value=s["org"])
    r = op(s, who, "shared-save", name=f"sh-{tag}.txt", text=f"shared {tag}")
    if need(r, "shared save"): d["shared"][f"sh-{tag}.txt"] = f"shared {tag}"
    for l in r.get("said", []):
        if "awaiting sync" in l: bad.append(f"shared save kept here: {l[:200]}")
    op(s, who, "set", name="space", value=None)
    repo = "r-" + tag
    out = apps(s, who, ["git", {"do": "create", "repo": repo, "description": "made in " + tag, "public": False}])
    if "ok" in out[0]: d["repos"].append(repo)
    else: bad.append(f"repo: {out[0]['err']}")
    if mail:
        for frm, to in ((who, "ann"), ("ann", "owner")):
            subject = f"m-{tag}-{'ann' if frm == 'ann' else 'owner'}"
            if need(op(s, frm, "mail-send", to=f"{to}@commonty.org", subject=subject, body="hello " + tag), f"mail from {frm}"):
                d["mail"].append(subject)
    need(op(s, who, "syncnow"), "sync")
    keep(d)
    say(f" made {tag} on {who} ({s['app'].get(who, 'old')}): " + ("all saved" if not bad else "PROBLEMS " + " || ".join(bad)))

def verify(s, who):
    d, bad = data(), []
    r = op(s, who, "syncnow")
    if not r["ok"]: bad.append(f"sync: {why(r)}")
    cache = W / "devices" / who / "commonty" / "cache"
    shutil.rmtree(cache, ignore_errors=True); cache.mkdir(exist_ok=True)
    lost = [n for n, t in d["files"].items() if (lambda r: not r["ok"] or r["out"] != t)(op(s, who, "get", name=n))] if len(d["files"]) <= 6 else []
    if not lost:
        for n in list(d["files"])[-6:]:
            r = op(s, who, "get", name=n)
            if not r["ok"] or r["out"] != d["files"][n]: lost.append(f"{n}: {why(r)}"); break
    if lost: bad.append(f"files {lost[:2]}")
    r = op(s, who, "list")
    if r["ok"]:
        miss = [n for n in d["files"] if n not in r["out"]]
        back = [n for n in d["gone"] if n in r["out"]]
        odd = [n for n in r["out"] if n not in d["files"] and not n.startswith(("big-", "f-", "photos/", "passwords/", "pages/", "mail/", "git/", "sh-", "saves/"))]
        if miss: bad.append(f"files not listed {miss[:3]}")
        if back: bad.append(f"deleted files back {back[:3]}")
        if odd: bad.append(f"odd entries in Files {odd[:5]}")
    else: bad.append(f"list: {why(r)}")
    pages = list(d["pages"].items())
    out = apps(s, who, ["pages", {"do": "open"}], *[["pages", {"do": "read", "page": p["id"]}] for _, p in pages])
    if "ok" in out[0]:
        titles = [n["title"] for n in out[0]["ok"]["tree"]]
        miss = [t for t, p in pages if f"Big {t}" not in titles]
        if miss: bad.append(f"pages not in tree {miss}")
        if out[0]["ok"].get("said") or out[0]["ok"].get("behind"): bad.append(f"pages says {out[0]['ok'].get('said')} {out[0]['ok'].get('behind')}")
        for (t, p), o in zip(pages, out[1:]):
            if "err" in o: bad.append(f"page {t}: {o['err'][:150]}"); break
            texts = [b.get("text") for b in o["ok"].get("blocks", [])]
            if p["last"] not in texts and t in [x for x, _ in pages]:
                bad.append(f"page {t}: {len(texts)} blocks, last line missing"); break
    else: bad.append(f"pages: {out[0]['err']}")
    out = apps(s, who, ["photos", {"do": "refresh"}], ["photos", {"do": "summary"}], ["git", {"do": "refresh"}], ["git", {"do": "repos"}])
    if "ok" in out[1]:
        n = sum(m["count"] for m in out[1]["ok"])
        if n != d["photos"]: bad.append(f"photos {n} of {d['photos']}")
    else: bad.append(f"photos: {out[1]['err']}")
    if "ok" in out[3]:
        names = json.dumps(out[3]["ok"])
        miss = [r_ for r_ in d["repos"] if r_ not in names]
        if miss: bad.append(f"repos not listed {miss}")
    else: bad.append(f"repos: {out[3]['err']}")
    r = op(s, who, "pw", action={"do": "items"})
    if r["ok"]:
        names = json.dumps(r["out"])
        miss = [n for n in d["pw"] if f'"{n}"' not in names]
        back = [n for n in d["pwgone"] if f'"{n}"' in names]
        if miss: bad.append(f"passwords missing {miss}")
        if back: bad.append(f"deleted passwords back {back}")
    else: bad.append(f"passwords: {why(r)}")
    op(s, "ann", "set", name="space", value=s["org"])
    if who == "laptop":
        lost = []
        for n, t in list(d["shared"].items())[-4:]:
            r = op(s, "ann", "shared-view", name=n)
            if not r["ok"] or r["out"].get("text") != t: lost.append(f"{n}: {why(r)}")
        if lost: bad.append(f"shared, read by ann ({s['app'].get('ann', 'old')}): {lost[:2]}")
    op(s, "ann", "set", name="space", value=None)
    op(s, who, "mail-take")
    r = op(s, who, "mail-list")
    if r["ok"]:
        got = [e["subject"] for e in r["out"]["entries"]]
        miss = [m for m in d["mail"] if m.endswith("-ann") and m not in got]
        if miss: bad.append(f"mail not arrived {miss}")
    else: bad.append(f"mail: {why(r)}")
    say(f" {who} ({s['app'].get(who, 'old')}) reads: " + ("everything" if not bad else "PROBLEMS " + " || ".join(bad)))

def head(s, t):
    say(f"--- {t} | devices " + ",".join(f"{w}={s['app'].get(w, 'old')}" for w in DEVICES + ('ann',)) + " | boxes " + ",".join(b['version'] for b in s['boxes'].values()) + f" | storage/mail {s['storage']['version']} | users {USERS}")

def all_read(s):
    for w in DEVICES: verify(s, w)

def settle(s, who=DEVICES):
    for w in who: op(s, w, "syncnow")

def cross(s, editor, reader, tag):
    """one device changes what was there, another looks"""
    d, bad = data(), []
    ev, rv = s["app"].get(editor, "old"), s["app"].get(reader, "old")
    # files: the same name saved again
    name = "shared-edit.txt"
    text = f"changed in {tag} by {editor}"
    if op(s, editor, "put", name=name, text=text)["ok"]: d["files"][name] = text
    else: bad.append("overwrite failed")
    # passwords: one to the trash
    items = op(s, editor, "pw", action={"do": "items"})
    live = [i for i in items["out"]["items"] if not i.get("deletedDate")] if items["ok"] else []
    gone_pw = None
    if len(live) > 2:
        it = live[0]
        r = op(s, editor, "pw", action={"do": "trash", "id": it["id"], "on": True})
        if r["ok"]: gone_pw = it["id"]
        else: bad.append(f"password trash: {why(r)}")
    # photos: one to the trash
    out = apps(s, editor, ["photos", {"do": "refresh"}], ["photos", {"do": "open"}])
    gone_ph = None
    if "ok" in out[1] and out[1]["ok"].get("first") and d["photos"] > 2:
        gone_ph = out[1]["ok"]["first"]["entries"][0]["id"]
        o = apps(s, editor, ["photos", {"do": "trash", "id": gone_ph}])[0]
        if "ok" in o: d["photos"] -= 1
        else: bad.append(f"photo trash: {o['err']}"); gone_ph = None
    # pages: a block of an old page changed and one deleted; a database row added and one deleted
    tags = [t for t in d["pages"]]
    pg = d["pages"][tags[0]]
    o = apps(s, editor, ["pages", {"do": "open"}], ["pages", {"do": "read", "page": pg["id"]}])
    blocks = o[1].get("ok", {}).get("blocks", [])
    gone_text = new_text = None
    if len(blocks) > 10:
        new_text, gone_text = f"edited {tag}", blocks[6]["text"]
        e = apps(s, editor, ["pages", {"do": "open"}], ["pages", {"do": "edit", "page": pg["id"], "edits": [
            {"do": "set_text", "block": blocks[5]["id"], "text": new_text}, {"do": "delete_block", "block": blocks[6]["id"]}]}])
        if "err" in e[1]: bad.append(f"page edit: {e[1]['err']}")
    else: bad.append(f"page read on editor: {str(o[1])[:150]}")
    if not d.get("db"):
        o = apps(s, editor, ["pages", {"do": "open"}], ["pages", {"do": "add_page", "kind": "database"}])
        if "ok" in o[1]: d["db"] = {"id": o[1]["ok"]["id"], "rows": []}
    row, gone_row = f"row-{tag}".replace("_", "-"), (d["db"]["rows"][0] if len(d.get("db", {}).get("rows", [])) > 1 else None)
    edits = [{"do": "add_row", "row": row}, {"do": "set_cell", "row": row, "prop": "name", "value": row}] + ([{"do": "delete_row", "row": gone_row}] if gone_row else [])
    o = apps(s, editor, ["pages", {"do": "open"}], ["pages", {"do": "db_edit", "page": d["db"]["id"], "edits": edits}])
    if "ok" in o[1]:
        d["db"]["rows"] = [x for x in d["db"]["rows"] if x != gone_row] + [row]
    else: bad.append(f"db edit: {o[1].get('err', '')[:150]}")
    keep(d)
    settle(s, [editor, reader]); settle(s, [editor, reader])
    # the reader
    r = op(s, reader, "get", name=name)
    if not r["ok"] or r["out"] != text: bad.append(f"overwritten file reads {str(r['out'])[:80]}")
    items = op(s, reader, "pw", action={"do": "items"})
    if items["ok"] and gone_pw:
        it = [i for i in items["out"]["items"] if i["id"] == gone_pw]
        if it and not it[0].get("deletedDate"): bad.append("trashed password still live")
    elif not items["ok"]: bad.append(f"passwords: {why(items)}")
    o = apps(s, reader, ["photos", {"do": "refresh"}], ["photos", {"do": "open"}], ["pages", {"do": "open"}], ["pages", {"do": "read", "page": pg["id"]}], ["pages", {"do": "db_read", "page": d["db"]["id"]}])
    if "ok" in o[1] and gone_ph and o[1]["ok"].get("first"):
        if gone_ph in [e["id"] for e in o[1]["ok"]["first"]["entries"]]: bad.append("trashed photo still in timeline")
    elif "err" in o[1]: bad.append(f"photos: {o[1]['err'][:150]}")
    if "ok" in o[3]:
        texts = [b.get("text") for b in o[3]["ok"]["blocks"]]
        if new_text and new_text not in texts: bad.append("page edit not seen")
        if gone_text and gone_text in texts: bad.append("deleted block still there")
        if o[3]["ok"].get("behind"): bad.append(f"page behind: {o[3]['ok']['behind']}")
    else: bad.append(f"page read: {o[3]['err'][:150]}")
    if "ok" in o[4]:
        have = json.dumps(o[4]["ok"])
        miss = [x for x in d["db"]["rows"] if x not in have]
        if miss: bad.append(f"rows missing {miss}")
        if gone_row and f'"{gone_row}"' in have: bad.append(f"deleted row still shows")
    else: bad.append(f"db read: {o[4]['err'][:150]}")
    say(f" changes on {editor} ({ev}) seen on {reader} ({rv}): " + ("all of them" if not bad else "PROBLEMS " + " || ".join(bad)))

def all_read(s):
    settle(s, DEVICES + ("ann",))
    for w in DEVICES: verify(s, w)

def jump(s, to):
    """the clock moved on; boxes and the mail box say again where they are"""
    (W / "faketime").write_text(to)
    for b, x in list(s["boxes"].items()): reh.box(s, b, x["version"])
    reh.mailbox(s, s["boxes"]["box1"]["version"]); reh.save(s)

def bucket(s, who, name, obj, make=False, put=True):
    r = op(s, who, "bucket", name=name, object=obj, make=make, put=(f"object {obj} by {who}" if put else None))
    if not r["ok"]: say(f" bucket on {who} ({s['app'].get(who, 'old')}): FAILED {why(r)}"); return
    say(f" bucket on {who}: put {str(r['out']['put'])[-60:]} get {r['out']['get'][-160:]}")
