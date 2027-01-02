# Writes tests/monty/fixtures/files+photos+movies@v1.json and tests/monty/eval/w5.jsonl from the manifests and phrasings.
# usage: python3 core/monty/all/eval-gen.py <path to tests/monty>   (W3, tests/monty/README.md, has the format)
import re, json, subprocess, sys
import os
here = os.path.dirname(os.path.abspath(__file__))
core = here + "/../../"
sources = {"files": "monty/w5/src/files.rs", "photos": "photos/monty/src/lib.rs", "photos-editor": "photos/monty/src/editor.rs", "movies": "movies/monty/src/lib.rs"}
out = sys.argv[1]
# the manifests, as the crate builds them (W3's registry format is a subset)
m = json.loads(subprocess.check_output(["cargo","run","-q","-p","commonty-monty-all","--example","dump"], cwd=here))
def ptype(t):
    t=dict(t); ty=t.pop("type")
    if ty=="path": return {"type":"text","max":200}
    if ty=="date": return {"type":"text","max":20}
    return {"type":ty, **t}
def params(ps): return [{"name":p["name"],**ptype(p["ty"])} for p in ps]
places=[];routines=[];actions=[]
for mf in m:
    for p in mf["places"]:
        places.append({"id":p["id"],"title":p["title"],"description":p["description"],"say":p["say"],"params":params(p["params"])})
    for r in mf["routines"]:
        routines.append({"id":r["id"],"title":r["title"],"description":r["description"]})
    for a in mf["actions"]:
        actions.append({"id":a["id"],"title":a["title"],"description":a["description"],"effect":a["effect"],"params":params(a["params"])})
O=lambda k,t,d,o="member":{"id":f"{k}:{t}","kind":k,"title":t,"description":d,"origin":o}
items=[O("folder","Taxes","Taxes, 41 files"),O("folder","Backup","Backup, 120 files"),O("folder","Receipts 2026","Receipts 2026, 33 files"),
 O("file","budget.txt","In Taxes"),O("file","notes.md","In your files"),O("file","lease.pdf","In your files"),O("file","passport scan.pdf","In your files"),O("file","recipe.txt","In your files"),
 O("album","Holiday","12 photos, 2025-08-01 to 2025-08-14"),O("album","Lisbon 2026","40 photos, 2026-05-02 to 2026-05-09"),O("album","Wedding","210 photos, 2024-06-15"),O("album","Kids","300 photos, 2023-01-02 to 2026-11-30"),O("album","Summer trip","60 photos, 2025-07-01 to 2025-07-20"),
 O("photo","IMG_0412.jpg","Taken 2026-05-03"),O("photo","IMG_0413.jpg","Taken 2026-05-03"),O("photo","IMG_0414.jpg","Taken 2026-05-04"),O("title","Alien","Film, 1979","foreign"),O("title","Severance","Show, 2 seasons","foreign"),O("title","The Godfather","Film, 1972","foreign"),O("title","The Bear","Show, 3 seasons","foreign")]
R=lambda k,t:{"id":f"{k}:{t}","kind":k,"title":t}
sel=[R("photo","IMG_0412.jpg"),R("photo","IMG_0413.jpg"),R("photo","IMG_0414.jpg")]
screens={
 "w5-files-home":{"app":"files","place":"files.home","title":"Files","summary":"Files, the top, 3 folders, 4 files"},
 "w5-files-taxes":{"app":"files","place":"files.folder","title":"Taxes","summary":"Files, folder Taxes, 0 folders, 6 files","visible":[R("file","budget.txt")]},
 "w5-photos":{"app":"photos","place":"photos.timeline","title":"Photos","summary":"Photos, timeline, 8214 photos and videos, 0 in the Trash, 3 selected","selection":sel,"visible":sel},
 "w5-photos-album":{"app":"photos","place":"photos.album","title":"Lisbon 2026","summary":"Photos, album Lisbon 2026, 3 selected","selection":sel},
 "w5-photo-open":{"app":"photos","place":"photos.timeline","title":"Photos","summary":"Photos, one photo open in the editor"},
 "w5-movies":{"app":"movies","place":"movies.all","title":"Movies & TV","summary":"Movies & TV, all, 120 films, 14 shows"},
}
name="files+photos+movies@v1"
json.dump({"name":name,"places":places,"routines":routines,"actions":actions,"items":items,"screens":screens},open(f"{out}/fixtures/{name}.json","w"),indent=1)
# phrasings and the right decision for each
ph=[]
# (the newest last: the cases before keep their numbers)
for f in ("files","photos","movies","photos-editor"):
    src=open(core+sources[f]).read()
    ph+=re.findall(r'p\("([a-z.\-]+)", "([^"]+)"\)',src)
ITEM={ # text -> (item id | None)
 "open the taxes folder":"folder:Taxes","go to my tax papers":"folder:Taxes","tax folder":"folder:Taxes","show me what is in the backup folder":"folder:Backup",
 "open folder Receipts 2026":"folder:Receipts 2026","tax folder shar":"folder:Taxes",
 "open the lease":"file:lease.pdf","show me budget.txt":"file:budget.txt","read notes.md":"file:notes.md","open that file called passport scan":"file:passport scan.pdf","the file named recipe":"file:recipe.txt",
 "open the holiday album":"album:Holiday","go to the Lisbon 2026 album":"album:Lisbon 2026","show me the wedding album":"album:Wedding","that album of the kids":"album:Kids","album summer trip":"album:Summer trip",
 "play the godfather":"title:The Godfather","open Severance":"title:Severance","watch that film with the heist":None,"go to season two of the bear":"title:The Bear","put on alien":"title:Alien",
}
ARGS={ # text -> x
 "delete budget.txt":["file:budget.txt"],"remove the file notes.md":["file:notes.md"],"get rid of the old lease":["file:lease.pdf"],"delete that file":["file:budget.txt"],"erase passport scan":["file:passport scan.pdf"],
 "list my files":[""],"what files do I have in taxes":["Taxes"],"list everything in the receipts folder":["Receipts 2026"],"show every file name":[""],"ls taxes":["Taxes"],
 "list my photos from last summer":["last summer"],"what photos do I have of the beach":["beach"],"list my videos":["videos"],"photos from 2025":["2025"],"find pictures of the dog":["dog"],
 "add these to the holiday album":["album:Holiday","photo:IMG_0412.jpg"],"put the selected photos in Lisbon":["album:Lisbon 2026","photo:IMG_0412.jpg"],"add this photo to the kids album":["album:Kids","photo:IMG_0412.jpg"],
 "move these three into the wedding album":["album:Wedding","photo:IMG_0412.jpg"],"file these under the Kids album":["album:Kids","photo:IMG_0412.jpg"],"list my albums with counts":[],"how many albums do I have":[],"what are my albums called":[],"list albums":[],"how many photos are in each album":[],
 "take these out of the holiday album":["album:Holiday","photo:IMG_0412.jpg"],"remove the selected from this album":["album:Lisbon 2026","photo:IMG_0412.jpg"],"remove this photo from the album":["album:Lisbon 2026","photo:IMG_0412.jpg"],
 "not in the wedding album":["album:Wedding","photo:IMG_0412.jpg"],"pull these out of the Kids album":["album:Kids","photo:IMG_0412.jpg"],
 "turn June 2025 into a video":["2025-06-01","2025-06-30"],"best of June 2025":["2025-06-01","2025-06-30"],
 "make a collage of these photos":["photo:IMG_0412.jpg"],"turn the selected photos into a collage":["photo:IMG_0412.jpg"],"put these pictures on one page":["photo:IMG_0412.jpg"],
 "delete these photos":["photo:IMG_0412.jpg"],"trash the selected photos":["photo:IMG_0412.jpg"],"move this picture to the trash":["photo:IMG_0412.jpg"],"get rid of these":["photo:IMG_0412.jpg"],"delete this photo":["photo:IMG_0412.jpg"],
}
ARGS.update({ # in the photo open in the editor
 "select the red car":["red car"],"select the people":["people"],"select the sky in this photo":["sky"],"can you select the dog?":["dog"],"选中天空":["sky"],"选择红色的车":["red car"],
 "take out the people behind us":["people behind us"],"remove the trash can":["trash can"],"get rid of the power lines":["power lines"],"please take the red car out":["red car"],"去掉后面的人":["people behind"],"把垃圾桶去掉":["trash can"],"请帮我把路人去掉":["people behind"],
 "blur the background":["blur"],"make the background white":["white"],"black background please":["black"],"put the background back":["own"],"背景虚化":["blur"],"把背景换成白色":["white"],
 "make it sharper":[],"sharpen this photo":[],"make this picture clearer please":[],"让照片更清晰":[],"清晰一点":[],
 "make it a bit brighter":["lighter"],"darken the photo":["darker"],"it's too dark":["lighter"],"亮一点":["lighter"],"把照片调暗一点":["darker"],"太亮了":["darker"],
})
pid={p["id"] for p in places};rid={r["id"] for r in routines};aid={a["id"] for a in actions}
def screen(t,text):
    if t.startswith("files."): return "w5-files-taxes" if text in ("show me budget.txt","read notes.md") else "w5-files-home"
    if t.startswith("movies."): return "w5-movies"
    if t in ("photos.album-add","photos.album-remove"): return "w5-photos" if "album" not in text or "this album" not in text else "w5-photos-album"
    if t=="photos.move-to-trash": return "w5-photos"
    if t in ("photos.select-in","photos.take-out","photos.background","photos.sharper","photos.light"): return "w5-photo-open"
    return "w5-photos"
cases=[]
for n,(t,text) in enumerate(ph,1):
    item=ITEM.get(text)
    if t in pid:
        e={"k":"go","p":t}
        if item: e["i"]=item
        tags=["navigation","w5"]
    elif t in rid: e={"k":"run","r":t}; tags=["routine","w5"]
    else:
        x=ARGS.get(text)
        if x is None: continue   # a fragment with no target: left to the people-written set
        e={"k":"do","a":t,"x":x}; tags=["action","w5"]
        if t in ("photos.move-to-trash","files.delete"): tags.append("risky")
    if text in ("tax folder shar",) : tags.append("fragment")
    cases.append({"id":f"w5-{n:03}","registry":f"fixture:{name}","state":"screen:"+screen(t,text),"message":text,"expect":e,"tags":tags})
with open(f"{out}/eval/w5.jsonl","w") as f:
    for c in cases: f.write(json.dumps(c)+"\n")
print(len(cases),"cases")
