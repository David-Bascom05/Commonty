#!/usr/bin/env python3
"""Make the games catalogue from Pelican's eggs (MIT): every Steam dedicated
server in games-steamcmd, and the games curated.json picks from
games-standalone and minecraft. Run by hand when the eggs should move; the
result is committed, and names the commit of each checkout it came from.

  for r in games-steamcmd games-standalone minecraft; do
    git clone https://github.com/pelican-eggs/$r eggs/$r
  done
  core/games/catalogue/resolve.py eggs core/games/core/src app/web/screens/games

Writes catalogue.json (every recipe: what a server's runner reads), and in
the app's folder library.json (what the Games screen draws). Covers are not
carried: the app fetches each game's Steam library cover when it is shown
(games.md, The Games screen); here only whether Steam has one is asked. A
store id or cover already in the catalogue is not looked up again.
"""

import glob
import json
import os
import re
import subprocess
import sys
import time
import urllib.parse
import urllib.request

eggs_root, out_dir, app_dir = sys.argv[1:4]
here = os.path.dirname(os.path.abspath(__file__))
curated = json.load(open(os.path.join(here, "curated.json")))
catalogue_path = os.path.join(out_dir, "catalogue.json")
UA = {"User-Agent": "commonty-games-catalogue/1 (+https://commonty.org)"}

# the eggs' names for settings, and ours: the four every game has come first
OURS = {
    "SERVER_NAME": "name",
    "SRV_NAME": "name",
    "HOSTNAME": "name",
    "SERVERNAME": "name",
    "PASSWORD": "password",
    "SERVER_PASSWORD": "password",
    "SRV_PASSWORD": "password",
    "SERVER_PW": "password",
    "MAX_PLAYERS": "players",
    "MAXPLAYERS": "players",
    "MAX_SLOTS": "players",
    "SLOTS": "players",
    "SERVER_MAX_PLAYERS": "players",
    "WORLD": "world",
    "WORLD_NAME": "world",
    "LEVEL_NAME": "world",
    "SAVE_NAME": "world",
    "MAP": "world",
    "SRCDS_MAP": "world",
}
LABELS = {"name": "Server name", "password": "Password", "players": "Players", "world": "World"}
# what a person never sees: logins, branches, paths; they keep their defaults
HIDE = {
    "SRCDS_APPID",
    "SRCDS_BETAID",
    "SRCDS_BETAPASS",
    "VALIDATE",
    "LD_LIBRARY_PATH",
    "CONSOLE_FILTER",
    "STEAM_USER",
    "STEAM_PASS",
    "STEAM_AUTH",
    "WINETRICKS_RUN",
    "WINDOWS_INSTALL",
    "INSTALL_FLAGS",
    "ADDITIONAL_ARGS",
    "SERVER_JARFILE",
    "BOX64_DYNAREC_SAFEFLAGS",
    "RCON_ENABLED",
    "RCON_PASSWORD",
    "RCON_PASS",
    "ADMIN_PASSWORD",
}
ADMIN_PASSWORD = {
    "var": "RCON_PASSWORD",
    "label": "Admin password",
    "help": "The game takes its admin's commands where its players join, so guests can join only while this is strong: at least 12 letters and digits. One is made for a new server. Set it here and not in server.cfg, whose own would count instead.",
    "kind": "password",
    "default": "",
    "editable": True,
    "required": False,
    "max_len": 64,
}
PORTS = re.compile(r"PORT$|^PORT_|_PORT_")
APP_VARS = ("SRCDS_APPID", "APP_ID", "APPID", "STEAM_APPID")


def git(repo, *args):
    return subprocess.run(["git", "-C", repo, *args], capture_output=True, text=True, check=True).stdout.strip()


def fetch(url, binary=False, method="GET"):
    for attempt in range(3):
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers=UA, method=method), timeout=20) as r:
                return r.read() if binary else json.load(r)
        except urllib.error.HTTPError as e:
            if e.code == 404:
                return None
        except Exception:
            pass
        time.sleep(5 * (attempt + 1))
    return None


def store_id(term):
    q = urllib.parse.quote(term)
    items = (fetch(f"https://store.steampowered.com/api/storesearch/?term={q}&l=english&cc=US") or {}).get("items", [])
    time.sleep(1.5)
    return items[0]["id"] if items else None


# the host the app fetches covers from (app/tauri/src/games.rs)
COVER = "https://cdn.cloudflare.steamstatic.com/steam/apps/{}/library_600x900.jpg"


def cover(game):
    return fetch(COVER.format(game), binary=True, method="HEAD") is not None


def disk_bytes(app, wine):
    info = fetch(f"https://api.steamcmd.net/v1/info/{app}")
    time.sleep(1)
    if not info:
        return None
    want = "windows" if wine else "linux"
    total = 0
    for depot in ((info.get("data") or {}).get(str(app), {}).get("depots") or {}).values():
        if not isinstance(depot, dict) or "manifests" not in depot:
            continue
        oslist = (depot.get("config") or {}).get("oslist")
        if oslist and want not in oslist.split(","):
            continue
        size = (depot["manifests"].get("public") or {}).get("size")
        if size:
            total += int(size)
    return total or None


def jsonish(v, default):
    if isinstance(v, str):
        try:
            return json.loads(v) if v.strip() else default
        except ValueError:
            return default
    return v if v is not None else default


def pick(folder):
    """One egg a folder: Pelican's own JSON, else Pterodactyl's, never the ARM one."""
    files = [f for f in sorted(glob.glob(os.path.join(folder, "*.json"))) if "egg" in os.path.basename(f)]
    files = [f for f in files if "a-r-m64" not in f and "arm64" not in f.lower()]
    own = [f for f in files if "pterodactyl" not in os.path.basename(f)]
    return (own or files or [None])[0]


def startup_of(d):
    if isinstance(d.get("startup"), str):
        return d["startup"]
    cmds = d.get("startup_commands") or {}
    return next(iter(cmds.values()), None) if isinstance(cmds, dict) else None


def setting(v):
    k = v["env_variable"]
    rules = v.get("rules", "")
    rules = rules if isinstance(rules, list) else str(rules or "").split("|")
    rules = [r.strip() for r in rules]
    kind = "text"
    entry_default_blank = False
    if any(r in ("integer", "numeric", "int") or r.startswith("digits") for r in rules):
        kind = "number"
    if "boolean" in rules or "bool" in rules:
        kind = "bool"
    # a credential, read as commonty-games-core's settings::is_credential does
    parts = k.upper().split("_")
    text = ((v.get("name") or "") + " " + (v.get("description") or "")).lower()
    args = any(p in ("FLAGS", "ARGS", "ARGUMENTS", "PARAMS", "OPTIONS", "CMD", "COMMAND", "LINE", "STARTUP") for p in parts)
    if args:
        text = ""
    steam_login = k.upper() in ("STEAM_PASS", "STEAM_PASSWORD", "STEAM_AUTH", "STEAM_ACC", "STEAM_GUARD", "SRCDS_BETAPASS")
    secret_parts = ("TOKEN", "GSLT", "SECRET", "KEY", "APIKEY", "AUTHKEY", "LICENSE", "LICENCE")
    if kind == "text" and not any(r.startswith("in:") for r in rules) and (
        steam_login
        or any(p in secret_parts or p.endswith(("TOKEN", "APIKEY")) for p in parts)
        or any(w in text for w in ("token", "secret", "api key", "apikey"))
    ):
        # a token or key the member gives: never the egg's default
        kind = "password"
        entry_default_blank = True
    if kind == "text" and not any(r.startswith("in:") for r in rules) and (
        any(p in ("PASSWORD", "PASSWD", "PASS", "PW", "PWD", "PASSPHRASE") or p.endswith(("PASSWORD", "PASSWD")) for p in parts)
        or ("RCON" in parts and not {"PORT", "ENABLE", "ENABLED", "IP", "HOST"} & set(parts))
        or any(w in text for w in ("password", "passwd", "passphrase"))
    ):
        kind = "password"
    entry = {
        "var": k,
        "label": v.get("name") or k,
        "default": "" if v.get("default_value") is None or entry_default_blank else str(v["default_value"]),
        "kind": kind,
        "help": v.get("description") or "",
        "editable": bool(v.get("user_editable", True)) and k not in HIDE,
        "required": "required" in rules,
    }
    for r in rules:
        if r.startswith("in:"):
            entry["choices"] = r[3:].split(",")
        m = re.match(r"max:(\d+)$", r)
        if m and kind != "number":
            entry["max_len"] = int(m.group(1))
    if k == "AUTO_UPDATE":
        entry.update(label="Update on start", default="0", kind="bool")
    ours = OURS.get(k)
    # an egg's PASSWORD may be for telnet or rcon: then it keeps the egg's label
    if ours == "password" and re.search(r"rcon|telnet|admin", entry["label"] + " " + entry["help"], re.I):
        ours = None
    if ours:
        entry["ours"] = ours
        entry["label"] = LABELS[ours]
    return entry


def slug(name):
    return re.sub(r"[^a-z0-9]+", "-", name.lower()).strip("-")


old = {}
if os.path.exists(catalogue_path):
    old = {g["egg"]: g for g in json.load(open(catalogue_path))["games"]}

sources = {}
folders = []
for repo in ("games-steamcmd", "games-standalone", "minecraft"):
    path = os.path.join(eggs_root, repo)
    if git(path, "status", "--porcelain"):
        sys.exit(f"{repo} has changes; the catalogue would not say what it came from")
    sources[repo] = {"repo": git(path, "remote", "get-url", "origin"), "commit": git(path, "rev-parse", "HEAD")}
    if repo == "games-steamcmd":
        dirs = sorted({os.path.dirname(f) for f in glob.glob(os.path.join(path, "**", "*.json"), recursive=True)})
    else:
        dirs = [os.path.join(path, d) for d in curated["include"][repo]]
    folders += [(repo, d) for d in dirs]

games = []
for repo, folder in folders:
    p = folder if folder.endswith(".json") else pick(folder)
    if not p:
        sys.exit(f"no egg in {folder}")
    d = json.load(open(p))
    startup = startup_of(d)
    if not startup or "variables" not in d:
        continue
    vars_ = {v["env_variable"]: v for v in d["variables"]}
    app = next((str(vars_[k]["default_value"]) for k in APP_VARS if k in vars_), None)
    app = int(app) if app and app.isdigit() else None
    if repo == "games-steamcmd" and not app:
        continue
    images = " ".join((d.get("docker_images") or {}).values()).lower()
    wine = "wine" in images or "proton" in images
    name = re.sub(r"\s*[\(\[]?(wine|proton|dedicated\s*server|server)[\)\]]?\s*$", "", d["name"], flags=re.I).strip(" :-") or d["name"]
    extra = curated["games"].get(slug(name), {})
    gid = extra.get("id", slug(name))
    if extra.get("skip"):
        continue
    name = extra.get("name", name)
    egg = os.path.relpath(p, eggs_root)
    prev = old.get(egg, {})
    steam = prev.get("steam") or {}
    game = extra.get("game", steam.get("game"))
    if game is None and "game" not in steam and repo == "games-steamcmd":
        term = re.sub(r"\b(dedicated|server|srcds|hlds)\b", "", name, flags=re.I).strip(" :-")
        game = store_id(term) or store_id(name)
    has_cover = bool(game) and (prev.get("cover") if "cover" in prev and prev.get("steam", {}).get("game") == game else cover(game))
    cfg = d.get("config") or {}
    ready = jsonish(cfg.get("startup"), {})
    ready = ready.get("done") if isinstance(ready, dict) else None
    if isinstance(ready, list):
        ready = ready[0] if ready else None
    settings, named = [], set()
    for v in d["variables"]:
        # an egg may name a variable twice: the first stands
        if not PORTS.search(v["env_variable"]) and v["env_variable"] not in named:
            named.add(v["env_variable"])
            settings.append(setting(v))
    files = jsonish(cfg.get("files"), {})
    # an engine that takes its admin's commands on the game's own port
    # (catalogue.rs, `guests_closed`): the password is Commonty's to know
    if extra.get("admin_password"):
        settings.append(ADMIN_PASSWORD)
        startup += " +rcon_password {{RCON_PASSWORD}}"
        for path, spec in files.items():
            if path.endswith("server.cfg"):
                spec["find"]["rcon_password"] = 'rcon_password "{{env.RCON_PASSWORD}}"'
    ports = {k: None for k in vars_ if PORTS.search(k)}
    ports["SERVER_PORT"] = None
    for k in ports:
        dv = str((vars_.get(k) or {}).get("default_value") or "")
        if dv.isdigit():
            ports[k] = int(dv)
    ports.update(extra.get("ports", {}))
    if ports["SERVER_PORT"] is None:
        ports["SERVER_PORT"] = 27015
    # a port the egg names with no number of its own takes the next free one
    used = {v for v in ports.values() if v}
    nxt = ports["SERVER_PORT"] + 1
    for k in sorted(ports):
        if ports[k] is None:
            while nxt in used:
                nxt += 1
            ports[k] = nxt
            used.add(nxt)
    size = prev.get("disk_bytes")
    if size is None and app:
        size = disk_bytes(app, wine)
    memory = extra.get("memory_mib") or (8192 if wine else 6144)
    entry = {
        "id": gid,
        "name": name,
        "description": (d.get("description") or "").strip(),
        "source": repo,
        "egg": egg,
        "steam": {"app": app, "game": game},
        "cover": has_cover,
        "wine": wine,
        "memory_mib": memory,
        "cores": extra.get("cores", 4 if memory > 8192 else 2),
        "disk_bytes": size,
        "recipe": {
            "startup": extra.get("startup", startup),
            "ready": ready,
            "stop": cfg.get("stop") or "^C",
            "files": files,
            "install": (d.get("scripts") or {}).get("installation", {}).get("script") or "",
        },
        "settings": settings,
        "ports": ports,
    }
    # most servers stop after 15 minutes empty and back up every 15 minutes
    entry["auto_stop"] = {"enabled": True, "after_secs": 15 * 60, **extra.get("auto_stop", {})}
    entry["backup_secs"] = extra.get("backup_secs", 15 * 60)
    for k in ("join", "world", "mods", "rcon", "commands", "whitelist", "implicit_ports"):
        if k in extra:
            entry[k] = extra[k]
    if extra.get("description"):
        entry["description"] = extra["description"]
    games.append(entry)

# one entry per id: a Linux egg over a Wine one, else the first
seen = {}
for g in games:
    if g["id"] not in seen or (seen[g["id"]]["wine"] and not g["wine"]):
        seen[g["id"]] = g
games = sorted(seen.values(), key=lambda g: g["name"].lower())
missing = {extra.get("id", k) for k, extra in curated["games"].items()} - set(seen)
if missing:
    sys.exit(f"curated.json names games the eggs do not have: {sorted(missing)}")

with open(catalogue_path, "w") as f:
    json.dump({"version": 1, "eggs": sources, "games": games}, f, indent=1, sort_keys=True)
    f.write("\n")

# the screen's copy: what the library and the start form draw, nothing more
FREE_MIB = 4096

# the only recipe that reads AUTO_UPDATE; for the others it is their old host's
# image that did, and the form has its own "Update the game on each start"
READS_AUTO_UPDATE = {"longvinter"}


def library(g):
    return {
        "id": g["id"],
        "name": g["name"],
        "description": g["description"],
        "cover": g["steam"]["game"] if g["cover"] else None,
        "wine": g["wine"],
        "memory_mib": g["memory_mib"],
        "cores": g["cores"],
        "join": g.get("join"),
        "disk_bytes": g["disk_bytes"],
        "free": g["memory_mib"] <= FREE_MIB and g["cores"] <= 2,
        "mods": (g.get("mods") or {}).get("source"),
        "modded": (g.get("mods") or {}).get("players", "some") if g.get("mods") else None,
        "settings": [s for s in g["settings"] if s["editable"] and (s["var"] != "AUTO_UPDATE" or g["id"] in READS_AUTO_UPDATE)],
        "auto_stop": g["auto_stop"],
        "backup_secs": g["backup_secs"],
    }


with open(os.path.join(app_dir, "library.json"), "w") as f:
    json.dump([library(g) for g in games], f, separators=(",", ":"), sort_keys=True)
    f.write("\n")
print(len(games), "games,", sum(g["cover"] for g in games), "with covers,", sum(g["wine"] for g in games), "under Wine")

# what each takes for mods
subprocess.run([sys.executable, os.path.join(here, "mods.py")], check=True)
# the settings of a Minecraft world
subprocess.run([sys.executable, os.path.join(here, "minecraft.py")], check=True)
