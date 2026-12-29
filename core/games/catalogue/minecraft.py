#!/usr/bin/env python3
"""Minecraft's world settings on its form: what each egg lacks of these, with
its line in server.properties, into core/games/core/src/catalogue.json and the
app's library.json. Run by resolve.py; alone it changes nothing else. A server
made before a setting has no value for it, and keeps its own line
(commonty-games-core, spec.rs).
"""
import json, os

here = os.path.dirname(os.path.abspath(__file__))
catalogue_path = os.path.join(here, "../core/src/catalogue.json")
library_path = os.path.join(here, "../../../app/web/screens/games/library.json")

LEVELS = ["peaceful", "easy", "normal", "hard"]
MODES = ["survival", "creative", "adventure"]
# var, line in Java's and in Bedrock's file, label, default, choices, help
WORLD = [
    ("DIFFICULTY", "difficulty", "difficulty", "Difficulty", "easy", LEVELS, "For the whole world."),
    ("GAMEMODE", "gamemode", "gamemode", "Game mode", "survival", MODES, "For players who are new to the world. Whoever has played on it keeps the mode they have."),
    ("MAX_PLAYERS", "max-players", "max-players", "Players", "20", None, "The most who can play at once."),
    ("VIEW_DISTANCE", "view-distance", "view-distance", "View distance", "10", ["5", "6", "8", "10", "12", "16", "20", "24", "32"], "How many chunks players see around them. Fewer makes the server lighter."),
    ("WHITELIST", "white-list", "allow-list", "Whitelist", "false", ["false", "true"], ""),
]
LISTED = "Only players on the server's own list can play. Add each on the Console tab: {0} add and their name. This is what holds after each start, not {0} on or off."

with open(catalogue_path) as f:
    catalogue = json.load(f)
with open(library_path) as f:
    library = json.load(f)
seen = {g["id"]: g for g in library}
for g in catalogue["games"]:
    if g["id"] != "minecraft" and not g["id"].startswith("minecraft-"):
        continue
    bedrock = g["id"] == "minecraft-bedrock"
    find = g["recipe"]["files"]["server.properties"]["find"]
    have = {s["var"]: s for s in g["settings"]}
    for var, java, bed, label, default, choices, help in WORLD:
        line = bed if bedrock else java
        if line not in find:
            s = have.get(var)
            if s is None:
                s = have[var] = {"var": var, "kind": "text" if choices else "number", "editable": True, "required": True}
                g["settings"].append(s)
            s.update(label=label, default=default, help=help or LISTED.format("allowlist" if bedrock else "whitelist"))
            if choices:
                s["choices"] = choices
            if var == "MAX_PLAYERS":
                s["ours"] = "players"
            find[line] = "{{server.build.env.%s}}" % var
    form = seen[g["id"]]
    order = [w[0] for w in WORLD]
    form["settings"] = [s for s in form["settings"] if s["var"] not in order] + [{**have[v], "world": True} for v in order]
with open(catalogue_path, "w") as f:
    json.dump(catalogue, f, indent=1, sort_keys=True)
    f.write("\n")
with open(library_path, "w") as f:
    json.dump(library, f, separators=(",", ":"), sort_keys=True)
    f.write("\n")
