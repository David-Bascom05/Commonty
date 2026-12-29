#!/usr/bin/env python3
"""What each game's server takes for mods, from mods.json into the catalogue
and the screen's copy of it. resolve.py runs this last; run by hand it needs
no network.

mods.json has every game by its id: `folder`, `kind`, `ext`, `players` and
`list`, `tell` or `found` as commonty_games_core::catalogue::Mods has them, for mods a
person puts in as files; `ids`, for those its server fetches itself, with `startup` where the
startup line has no place for them: a piece of it, and what stands there
instead; `say`, what else the person must do, shown over them; `no`, why a
server takes none; or nothing, where a mod can't be added here yet."""
import json
import os
import sys

here = os.path.dirname(os.path.abspath(__file__))
catalogue_path = os.path.join(here, "../core/src/catalogue.json")
library_path = os.path.join(here, "../../../app/web/screens/games/library.json")

takes = json.load(open(os.path.join(here, "mods.json")))
catalogue = json.load(open(catalogue_path))
ids = {g["id"] for g in catalogue["games"]}
if set(takes) != ids:
    sys.exit(f"mods.json: not of the catalogue {sorted(set(takes) - ids)}, missing {sorted(ids - set(takes))}")
library = {g["id"]: g for g in json.load(open(library_path))}
for g in catalogue["games"]:
    t = takes[g["id"]]
    has = {k: v for k, v in t.items() if k not in ("say", "no", "startup")}
    if has:
        g["mods"] = {"source": "ids" if "ids" in has else "files", **g.get("mods", {}), **has}
    if "startup" in t:
        old, new = t["startup"]
        line = g["recipe"]["startup"]
        if new not in line:
            if line.count(old) != 1:
                sys.exit(f"{g['id']}: its startup line is another now")
            g["recipe"]["startup"] = line.replace(old, new)
    m = g.get("mods")
    if m and "no" in t:
        sys.exit(f"{g['id']} has mods and says it takes none")
    seen = library[g["id"]]
    seen["mods"] = m and m["source"]
    seen["modded"] = m and m.get("players", "some")
    seen["modSay"] = t.get("say")
    seen["noMods"] = t.get("no")
    # whole folders may be its mods, and it may have an order
    seen["modFolders"] = bool(m) and m.get("kind", "package") in ("package", "packs") and m["source"] in ("files", "ficsit", "thunderstore")
    seen["modOrdered"] = bool(m and (m.get("list") or m.get("ids") or {}).get("ordered"))
    # a site of its own where the app looks for them
    if m and m.get("found"):
        seen["modFound"] = m["found"]
    # where the ids of its mods are from
    seen["modSite"] = m and m.get("ids", {}).get("site")
with open(catalogue_path, "w") as f:
    json.dump(catalogue, f, indent=1, sort_keys=True)
    f.write("\n")
with open(library_path, "w") as f:
    json.dump([library[g["id"]] for g in catalogue["games"]], f, separators=(",", ":"), sort_keys=True)
    f.write("\n")
print(sum(1 for g in catalogue["games"] if g.get("mods")), "games with mods,", sum("no" in t for t in takes.values()), "that take none")
