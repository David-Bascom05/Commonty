//! A server's worlds kept in its owner's storage with history (games.md,
//! Worlds). The box keeps a server's last few backups; the owner's app takes
//! each new one out over `commonty/game/1` (a zip archive, 4 MiB a piece)
//! and saves it as the newest version of `.commonty/games/<id>/world.zip`,
//! so storage's history is the world's: every backup a version, thinned as
//! storage thins any file's. `worlds.json` beside it says which backup each
//! version is. Files never shows `.commonty/`. Deleting a server leaves its
//! folder, so its worlds stay and can be put on another server of the game.
//! The taking runs behind the screen, a pass at a time, whenever the app
//! runs; rolling back puts a version on the box and rolls the server to it.
use crate::games::{Games, Known, Source};
use commonty_games_core::catalogue::bundled as catalogue;
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::Digest;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub const FOLDER: &str = ".commonty/games/";
/// a backup's piece, either way (the runner's)
pub const PIECE: u64 = 4 << 20;
/// a backup taken out, at most
pub const TAKE_MOST: u64 = 16 << 30;
/// a backup the box can hand out, unpacked (the runner's ARCHIVE_MAX)
const HANDED_MOST: u64 = 2 << 30;
/// servers one pass looks at, at most
const PASS_MOST: usize = 8;
// a zip with nothing in it: a backup of before that found no world
const EMPTY_ZIP: u64 = 22;
/// a pass every this long while the app runs
pub const PASS_EVERY: u64 = 300;
/// versions an index names, at most
const INDEX_MOST: usize = 2000;
pub(crate) const PIECE_WAIT: Duration = Duration::from_secs(200);
/// no pass writes to its file for longer without a word from it
const PART_MOST: Duration = Duration::from_secs(86_400);
const LOOK_WAIT: Duration = Duration::from_secs(8);
/// how long a roll back waits for a server's VM to come up
const UP_WITHIN: u64 = 600;

pub fn world_path(id: &str) -> String {
    format!("{FOLDER}{id}/world.zip")
}

pub fn index_path(id: &str) -> String {
    format!("{FOLDER}{id}/worlds.json")
}

/// Which server's worlds a folder holds, and which backup each version is
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Index {
    pub name: String,
    pub game: String,
    pub worlds: Vec<World>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct World {
    /// storage's version of world.zip
    pub version: String,
    /// the box's backup it is: its number there and when it was made
    pub save: u64,
    pub at: u64,
    pub bytes: u64,
    /// its mods' files are not in it, only a list of them
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub without_mods: bool,
}

/// The box's backup to take: its newest, unless that one was taken already
/// (by this device or another of the owner's) or is too large
pub fn to_take(backups: &Value, index: &Index) -> Option<(u64, u64, u64)> {
    let newest = backups["backups"].as_array()?.iter()
        .filter_map(|b| Some((b["save"].as_u64()?, b["at"].as_u64().unwrap_or(0), b["bytes"].as_u64().unwrap_or(0))))
        .max_by_key(|(save, at, _)| (*at, *save))?;
    let taken = index.worlds.iter().any(|w| w.save == newest.0 && w.at == newest.1);
    (!taken && newest.2 <= HANDED_MOST).then_some(newest)
}

/// The newest backup's size, where that keeps it from the owner's storage
pub fn too_large(backups: &Value) -> Option<u64> {
    let newest = backups["backups"].as_array()?.iter().max_by_key(|b| (b["at"].as_u64(), b["save"].as_u64()))?;
    newest["bytes"].as_u64().filter(|b| *b > HANDED_MOST)
}

// a backup on its way through this device
struct Part(std::path::PathBuf);

impl Part {
    fn new(dir: &std::path::Path, id: &str) -> Result<Part, String> {
        // what a pass cut short by a quit left of this server
        for old in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
            let old = old.map_err(|e| e.to_string())?;
            let old_enough = old.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t > PART_MOST);
            if old_enough && old.file_name().to_string_lossy().ends_with(".zip.part") {
                let _ = std::fs::remove_file(old.path());
            }
        }
        let mut n = [0u8; 8];
        getrandom::getrandom(&mut n).map_err(|e| e.to_string())?;
        Ok(Part(dir.join(format!("{id}.{}.zip.part", hex::encode(n)))))
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn node_ask(node: &str, req: Value) -> Value {
    json!({ "node": node, "req": req })
}

fn box_ask(node: &str, verb: Value) -> Value {
    json!({ "node": node, "box": verb })
}

/// The list as stored: none yet, or one that reads, or one that does not,
/// with its bytes. Never taken for each other
enum Stored {
    Missing,
    Read(Index),
    Unreadable(Vec<u8>),
}

fn stored_index(src: &dyn Source, id: &str) -> Result<Stored, String> {
    Ok(match src.store_read(&index_path(id))? {
        None => Stored::Missing,
        Some(b) => serde_json::from_slice(&b).map_or(Stored::Unreadable(b), Stored::Read),
    })
}

/// The list, or none yet. One that does not read is made again from the
/// versions of the world storage holds, with the name and game it still says
pub(crate) fn read_index(src: &dyn Source, id: &str) -> Result<Option<Index>, String> {
    let odd = match stored_index(src, id)? {
        Stored::Missing => return Ok(None),
        Stored::Read(i) => return Ok(Some(i)),
        Stored::Unreadable(b) => serde_json::from_slice::<Value>(&b).unwrap_or_default(),
    };
    let word = |k: &str| odd[k].as_str().unwrap_or_default().to_string();
    let mut versions = src.store_history(&world_path(id))?;
    versions.reverse();
    versions.sort_by_key(|(_, at, _)| *at);
    let mut index = Index { name: word("name"), game: word("game"), worlds: vec![] };
    for (version, at, bytes) in versions {
        // no box's backup is known for it: save 0
        add_world(&mut index, World { version, save: 0, at, bytes, without_mods: false });
    }
    Ok(Some(index))
}

/// `world` last in the list, once, and the oldest let go past the most
fn add_world(index: &mut Index, world: World) {
    index.worlds.retain(|w| w.version != world.version);
    index.worlds.push(world);
    let extra = index.worlds.len().saturating_sub(INDEX_MOST);
    index.worlds.drain(..extra);
}

/// The list written. One that does not read is first kept beside it, under a
/// name not used yet, as it was
fn write_index(src: &dyn Source, id: &str, index: &Index) -> Result<(), String> {
    if let Stored::Unreadable(odd) = stored_index(src, id)? {
        let mut n = 1;
        loop {
            let aside = format!("{FOLDER}{id}/worlds.unread-{n}.json");
            match src.store_read(&aside)? {
                None => break src.store_write(&aside, &odd)?,
                Some(b) if b == odd => break,
                Some(_) => n += 1,
            }
        }
    }
    src.store_write(&index_path(id), &serde_json::to_vec(index).map_err(|e| e.to_string())?)
}

// one of a server's backups, whole, from its box into `f`: its size and hash
fn fetch(src: &dyn Source, carrier: &[u8; 32], k: &Known, save: u64, f: &mut std::fs::File) -> Result<(u64, String), String> {
    let mut offset = 0u64;
    let mut sum = sha2::Sha256::new();
    loop {
        let p = src.ask(carrier, &box_ask(&k.node, json!({ "do": "backup-get", "save": save, "offset": offset })), PIECE_WAIT)?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(p["bytes_b64"].as_str().unwrap_or_default()).map_err(|_| "an odd piece of the backup")?;
        let total = p["total"].as_u64().unwrap_or(0);
        if p["offset"].as_u64() != Some(offset) || bytes.len() as u64 > PIECE || total > TAKE_MOST || offset + bytes.len() as u64 > total {
            return Err("an odd piece of the backup".into());
        }
        f.write_all(&bytes).map_err(|e| e.to_string())?;
        sum.update(&bytes);
        offset += bytes.len() as u64;
        if p["end"] == true {
            return Ok((offset, hex::encode(sum.finalize())));
        }
        if bytes.is_empty() {
            return Err("the backup ended early".into());
        }
    }
}

impl Games {
    /// Every owned server's newest backup taken into storage, if it is new;
    /// at most one pass at a time
    pub fn worlds_pass(&'static self, src: &Arc<dyn Source>, only: Option<&str>) {
        if !self.take_start(&**src) {
            return;
        }
        // the list as the controller says it, at most hourly from here: the
        // screen asks it more often while it is open
        let stale = self.list_asked(&**src).is_none_or(|at| src.now() > at.saturating_add(3600));
        if only.is_none() && stale {
            let r = src.controller("games", &Value::Null);
            self.list_heard(&**src, r);
        }
        self.moves_on(src);
        let ids: Vec<String> = match only {
            Some(id) => vec![id.to_string()],
            None => self.owned(&**src).into_iter().take(PASS_MOST).collect(),
        };
        for id in ids {
            // locked: the pass is over, and what it had is dropped with it
            if src.here().is_none() {
                return;
            }
            let r = self.known(&**src, &id).and_then(|k| self.take(&**src, &k));
            if let Err(e) = &r {
                eprintln!("games: the backup of {id} not taken: {e}");
            }
            self.took(&**src, &id, r.err());
        }
        self.take_end(&**src);
    }

    fn take(&self, src: &dyn Source, k: &Known) -> Result<(), String> {
        let carrier = k.carrier.ok_or("the app has not found its box yet")?;
        let list = src.ask(&carrier, &box_ask(&k.node, json!({ "do": "backups" })), LOOK_WAIT)?;
        let mut index = read_index(src, &k.id)?.unwrap_or_default();
        let Some((save, at, _)) = to_take(&list, &index) else {
            self.clear_old(src, k, &index);
            return Ok(());
        };
        let without_mods = list["backups"].as_array().is_some_and(|l| l.iter().any(|b| b["save"] == save && b["without_mods"] == true));
        // a file of this pass alone, gone with it whatever becomes of it
        let part = Part::new(&src.scratch()?, &k.id)?;
        let mut f = std::fs::File::create(&part.0).map_err(|e| e.to_string())?;
        let (offset, sha256) = fetch(src, &carrier, k, save, &mut f)?;
        // a stopped server's copy says its hash
        let said = list["backups"].as_array().into_iter().flatten().find(|b| b["save"] == save).and_then(|b| b["sha256"].as_str());
        if said.is_some_and(|s| s != sha256) {
            return Err("the backup did not come whole".into());
        }
        f.sync_all().map_err(|e| e.to_string())?;
        drop(f);
        let version = src.store_put(&world_path(&k.id), &part.0)?;
        drop(part);
        index.name = k.name.clone();
        index.game = k.game.clone();
        add_world(&mut index, World { version, save, at, bytes: offset, without_mods });
        write_index(src, &k.id, &index)
    }

    /// The world as a stopped server's box took it out, in storage: its
    /// version there and its hash. Taken now if no pass took it yet
    pub(crate) fn taken_out(&self, src: &dyn Source, k: &Known) -> Result<(String, String), String> {
        let carrier = k.carrier.ok_or("the app has not found its box yet")?;
        let list = src.ask(&carrier, &box_ask(&k.node, json!({ "do": "backups" })), LOOK_WAIT)?;
        let last = list["backups"].as_array().and_then(|b| b.iter().find(|b| b["final"] == true)).ok_or("its old box has no copy of the stopped world")?;
        let (save, at) = (last["save"].as_u64(), last["at"].as_u64().unwrap_or(0));
        let sha256 = last["sha256"].as_str().ok_or("its old box did not say what its copy is")?.to_string();
        self.take(src, k)?;
        let index = read_index(src, &k.id)?.unwrap_or_default();
        let w = index.worlds.iter().rfind(|w| Some(w.save) == save && w.at == at).ok_or("its world is not in your storage yet")?;
        Ok((w.version.clone(), sha256))
    }

    /// A kept world given to a server's box, a piece at a time: the backup it
    /// is there. With `sha256` the box keeps nothing else
    pub(crate) fn put_on(&self, src: &dyn Source, to: &Known, path: &str, version: &str, sha256: Option<&str>) -> Result<u64, String> {
        let carrier = to.carrier.ok_or("the app has not found its box yet")?;
        let mut offset = 0u64;
        loop {
            let (bytes, total) = src.store_piece(path, version, offset, PIECE as usize)?;
            let end = offset + bytes.len() as u64 >= total;
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            let mut put = json!({ "do": "backup-put", "offset": offset, "bytes_b64": b64, "end": end });
            // a box of before this knows no such word
            if let Some(s) = sha256 {
                put["sha256"] = json!(s);
            }
            let r = src.ask(&carrier, &box_ask(&to.node, put), PIECE_WAIT)?;
            offset += bytes.len() as u64;
            if end {
                return r["save"].as_u64().ok_or_else(|| "the box kept no backup".into());
            }
            if bytes.is_empty() {
                return Err("the world ended early".into());
            }
        }
    }

    /// The Worlds section: the backups kept in storage, newest first, those
    /// the box holds, and kept worlds of the game from servers deleted since
    pub fn worlds_of(&self, src: &dyn Source, id: &str) -> Result<Value, String> {
        let k = self.known(src, id)?;
        let kept = match read_index(src, id)? {
            Some(i) => shown(&i, &src.store_versions(&world_path(id))?, id),
            None => vec![],
        };
        let mine: Vec<String> = self.owned(src);
        // one whose box cannot be reached gives its worlds to another too
        let away = |o: &str| self.known(src, o).ok().and_then(|k| k.entry).is_some_and(|c| crate::games_moves::unreachable(&c));
        let mut others = vec![];
        for name in src.store_list(FOLDER) {
            let Some(other) = name.strip_prefix(FOLDER).and_then(|r| r.strip_suffix("/worlds.json")) else { continue };
            if other == id || (mine.iter().any(|m| m == other) && !away(other)) {
                continue;
            }
            let Some(i) = read_index(src, other)? else { continue };
            if i.game != k.game {
                continue;
            }
            let w = shown(&i, &src.store_versions(&world_path(other))?, other);
            if !w.is_empty() {
                others.push(json!({ "id": other, "name": i.name, "away": away(other), "worlds": w.into_iter().take(10).collect::<Vec<_>>() }));
            }
        }
        Ok(json!({ "kept": kept, "others": others }))
    }

    /// Back up now: the game saves and its box keeps the backup, then it is
    /// taken into storage behind the screen
    pub fn backup_now(&'static self, src: &Arc<dyn Source>, id: &str) -> Result<Value, String> {
        let k = self.known(&**src, id)?;
        let carrier = k.carrier.ok_or("the app has not found its box yet")?;
        let r = src.ask(&carrier, &node_ask(&k.node, json!({ "do": "save" })), PIECE_WAIT)?;
        if k.entry.is_some() {
            let (s, id) = (src.clone(), id.to_string());
            src.later(Box::new(move || self.worlds_pass(&s, Some(&id))));
        }
        Ok(r)
    }

    /// Roll back to a world: one the box holds (`save`), or a version kept in
    /// storage (`version`, of server `from`, this one's by default), put on
    /// the box first. The server's VM is started for it if it is off; the
    /// runner keeps the world as it was, puts the chosen one back and starts
    /// the game again. Behind the screen; the page shows how it goes.
    pub fn roll_back(&'static self, src: &Arc<dyn Source>, id: &str, a: &Value) -> Result<Value, String> {
        let k = self.known(&**src, id)?;
        let what = match (a["save"].as_u64(), a["version"].as_str()) {
            (Some(save), _) => Err(save),
            (None, Some(v)) => Ok((a["from"].as_str().unwrap_or(id).to_string(), v.to_string())),
            _ => return Err("which world".into()),
        };
        if !self.roll_start(&**src, id) {
            return Err("a roll back of it is under way".into());
        }
        let (s, id) = (src.clone(), id.to_string());
        src.later(Box::new(move || {
            let r = self.rolled(&*s, &k, what);
            self.roll_end(&*s, &id, r.err());
        }));
        Ok(json!({ "rolling": true }))
    }

    pub(crate) fn rolled(&self, src: &dyn Source, k: &Known, what: Result<(String, String), u64>) -> Result<(), String> {
        let carrier = k.carrier.ok_or("the app has not found its box yet")?;
        let up = |st: &Value| st["vm"] == true && st["spec"] == true;
        let mut st = src.ask(&carrier, &node_ask(&k.node, json!({ "do": "status" })), LOOK_WAIT)?;
        if !up(&st) {
            if st["vm"] != true {
                match &k.entry {
                    Some(c) if c["running"] != true => {
                        src.controller("game-change", &json!({ "id": k.id, "do": "start" }))?;
                    }
                    Some(_) => {}
                    None => return Err("start the server first".into()),
                }
            }
            let since = src.now();
            while !up(&st) {
                if src.here().is_none() {
                    return Err("locked".into());
                }
                if src.now() > since + UP_WITHIN {
                    return Err("the server did not come up".into());
                }
                src.sleep(Duration::from_secs(5));
                st = src.ask(&carrier, &node_ask(&k.node, json!({ "do": "status" })), LOOK_WAIT).unwrap_or(Value::Null);
            }
        }
        let save = match what {
            Err(save) => save,
            Ok((from, version)) => {
                self.put_on(src, k, &world_path(&from), &version, None)?
            }
        };
        src.ask(&carrier, &node_ask(&k.node, json!({ "do": "rollback", "save": save })), PIECE_WAIT)?;
        Ok(())
    }

    /// A kept world written to `to` on this device (desktop: Android has no
    /// save dialog to pick `to` with, commands.rs)
    #[cfg(not(target_os = "android"))]
    pub fn download(&self, src: &dyn Source, id: &str, a: &Value, to: &std::path::Path) -> Result<Value, String> {
        self.known(src, id)?;
        let from = a["from"].as_str().unwrap_or(id);
        let version = a["version"].as_str().ok_or("which world")?;
        let path = world_path(from);
        commonty_app_core::files::replace_file(to, |f| {
            let mut offset = 0u64;
            loop {
                let (bytes, total) = src.store_piece(&path, version, offset, PIECE as usize)?;
                f.write_all(&bytes).map_err(|e| e.to_string())?;
                offset += bytes.len() as u64;
                if offset >= total || bytes.is_empty() {
                    return Ok(json!({ "saved": true, "bytes": offset }));
                }
            }
        })
    }
}

/// The games whose worlds can be laid out from another host's zip for sure:
/// the rest take none, so no upload leaves a server with an empty world
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uploads {
    /// Minecraft's Java worlds: a folder with level.dat, and its dimensions
    Java,
    /// a folder with level.dat and the db folder beside it, named after the
    /// world (Bedrock); .mcworld is a zip of one
    Bedrock,
    /// a folder named after the world, or two files of before 1.0 (Valheim)
    Valheim,
    /// one file named after the world (Terraria)
    Terraria,
    /// Terraria's, and the mods' file beside it (tModLoader)
    Modded,
    /// a save, itself a zip, named after the world (Factorio)
    Factorio,
    /// the map's file, and its players' and tribes' beside it (ARK: Survival
    /// Evolved)
    Ark,
    /// the same in a folder of the map's name (ARK: Survival Ascended)
    Ascended,
    /// files that begin with the world's eight digits (Enshrouded)
    Enshrouded,
    /// a map's save, named by its size and seed (Rust)
    Rust,
    /// a folder with Level.sav, by the server's own number (Palworld)
    Palworld,
    /// a folder with main.ttw, in one of the map's name (7 Days to Die)
    SevenDays,
    /// the surface's and the caves' saves (Don't Starve Together)
    Starve,
    /// one file, named by the world's number (Core Keeper)
    Keeper,
    /// one file (Vintage Story)
    Vintage,
    /// a folder with SaveData.zip, by the save's number (Sons of the Forest)
    Sons,
    /// numbered saves, of which the server plays the last (V Rising)
    Rising,
    /// a folder with map_meta.bin, by the server's own name, and its rules
    /// beside (Project Zomboid)
    Zomboid,
}

/// What a server plays, for a world to be laid out as its own
#[derive(Clone, Debug, Default)]
pub struct Plays {
    /// the values of `Uploads::settings`
    pub set: Vec<String>,
    /// the files of its newest backup, where `Uploads::by_own` asks for them
    pub own: Vec<String>,
    /// of those, what goes back beside the new world as it is
    pub keep: Vec<(String, Vec<u8>)>,
    /// when it is put on, in seconds
    pub at: u64,
}

// the save every dedicated server of Enshrouded plays
const ENSHROUDED: &str = "3ad85aea";
// Rust's settings file lies in its world's folder: its lines are filled in as
// the server starts, where they are
const RUST_CFG: &str = "server.hostname \"\"\nserver.description \"\"\nserver.url \"\"\nserver.headerimage \"\"\nserver.logoimage \"\"\nserver.level \"Procedural Map\"\nserver.worldsize 3000\nserver.seed 1\nserver.tags \"\"\nserver.levelurl \"\"\n";

impl Uploads {
    pub fn of(game: &str) -> Option<Uploads> {
        match game {
            "minecraft" | "minecraft-modpack" | "minecraft-fabric" | "minecraft-forge" | "minecraft-neoforge" | "minecraft-paper" => Some(Uploads::Java),
            "minecraft-bedrock" => Some(Uploads::Bedrock),
            "valheim" | "valheim-bepinex" | "valheim-plus-mod" => Some(Uploads::Valheim),
            // not TShock yet: a box of before its start line's fix would take
            // the zip and play on in its own world
            "terraria" => Some(Uploads::Terraria),
            "terraria-tmodloader" => Some(Uploads::Modded),
            "factorio" => Some(Uploads::Factorio),
            "ark-survival-evolved" => Some(Uploads::Ark),
            "ark-survival-ascended" => Some(Uploads::Ascended),
            "enshrouded" => Some(Uploads::Enshrouded),
            // not rust-autowipe, which begins anew by itself
            "rust" | "rust-staging" => Some(Uploads::Rust),
            "palworld" => Some(Uploads::Palworld),
            "7-days-to-die" => Some(Uploads::SevenDays),
            "don-t-starve-together" => Some(Uploads::Starve),
            "core-keeper" => Some(Uploads::Keeper),
            "vintage-story" => Some(Uploads::Vintage),
            "sons-of-the-forest" => Some(Uploads::Sons),
            "v-rising" | "v-rising-bepinex" => Some(Uploads::Rising),
            "project-zomboid" => Some(Uploads::Zomboid),
            // not Satisfactory: its saves lie beside what the server knows of
            // its owner, and it takes a save in the game itself
            _ => None,
        }
    }

    /// The settings that say which world the server plays
    pub fn settings(self) -> &'static [&'static str] {
        match self {
            Uploads::Java | Uploads::Enshrouded | Uploads::Palworld | Uploads::SevenDays | Uploads::Starve | Uploads::Vintage | Uploads::Rising | Uploads::Zomboid => &[],
            Uploads::Keeper => &["WORLD_INDEX"],
            Uploads::Sons => &["SAVE_SLOT"],
            Uploads::Bedrock => &["WORLDNAME"],
            Uploads::Valheim => &["WORLD"],
            Uploads::Terraria | Uploads::Modded => &["WORLD_NAME"],
            Uploads::Factorio => &["SAVE_NAME"],
            Uploads::Ark | Uploads::Ascended => &["SERVER_MAP"],
            Uploads::Rust => &["WORLD_SIZE", "WORLD_SEED"],
        }
    }

    /// Whether only the world a server has says where one of its own lies
    pub fn by_own(self) -> bool {
        matches!(self, Uploads::Palworld | Uploads::SevenDays | Uploads::Keeper | Uploads::Vintage | Uploads::Sons | Uploads::Rising | Uploads::Zomboid)
    }

    /// Which files of a person's they are, and where the game keeps them on
    /// their own computer (Windows, where most play)
    pub fn which(self) -> &'static str {
        match self {
            Uploads::Java => "The world's folder, with level.dat in it. On your computer it is in %appdata%\\.minecraft\\saves.",
            Uploads::Bedrock => "The world's folder, with level.dat and db in it, or the .mcworld file Minecraft exports.",
            Uploads::Valheim => "The folder named after the world, or its .db and .fwl files from before Valheim 1.0. On your computer they are in %userprofile%\\AppData\\LocalLow\\IronGate\\Valheim\\worlds_local. A world in the Steam cloud is moved there under Manage saves in the game.",
            Uploads::Terraria => "The world's .wld file. On your computer it is in Documents\\My Games\\Terraria\\Worlds.",
            Uploads::Modded => "The world's .wld and .twld files. On your computer they are in Documents\\My Games\\Terraria\\tModLoader\\Worlds. Add the mods it was played with too.",
            Uploads::Factorio => "The save, a .zip file. On your computer it is in %appdata%\\Factorio\\saves.",
            Uploads::Ark | Uploads::Ascended => "The folder SavedArks, with the map's .ark file and the .arkprofile and .arktribe files in it.",
            Uploads::Enshrouded => "The world's files, named by eight letters and digits, such as 3ad85aea.",
            Uploads::Rust => "The server's folder, with the proceduralmap files and the player files in it. Rust does not read a world from before its last forced wipe.",
            Uploads::Palworld => "The world's folder, with Level.sav in it. On your computer it is in %localappdata%\\Pal\\Saved\\SaveGames. Whoever hosted it there begins with a new character.",
            Uploads::SevenDays => "The world's folder, with main.ttw in it, from the folder named after its map. On your computer it is in %appdata%\\7DaysToDie\\Saves. Only a world on the map this server plays.",
            Uploads::Starve => "The Cluster folder, with Master in it. On your computer it is in Documents\\Klei\\DoNotStarveTogether.",
            Uploads::Keeper => "The world's file, such as 0.world.gzip.",
            Uploads::Vintage => "The world's .vcdbs file. On your computer it is in %appdata%\\VintagestoryData\\Saves.",
            Uploads::Sons => "The save's folder, with SaveData.zip in it. A world that was played alone is first saved as a multiplayer game.",
            Uploads::Rising => "The world's folder, with its AutoSave files in it, saved by the same version of the game.",
            Uploads::Zomboid => "The world's folder, with map_meta.bin in it. On your computer it is in %userprofile%\\Zomboid\\Saves. This server keeps its own settings, mods and accounts. Whoever played it alone begins with a new character.",
        }
    }

    // a file that marks the folder it is in as the world: picked by itself,
    // the folder is meant
    fn heart(self, name: &str) -> bool {
        match self {
            Uploads::Java | Uploads::Bedrock => name == "level.dat",
            Uploads::Valheim => name.ends_with(".fwl2") || name.ends_with(".db2"),
            Uploads::Palworld => name == "Level.sav",
            Uploads::SevenDays => name == "main.ttw",
            Uploads::Sons => name == "SaveData.zip",
            Uploads::Zomboid => ZOMBOID.contains(&name),
            Uploads::Ark | Uploads::Ascended => name.ends_with(".ark"),
            Uploads::Rust => name.starts_with("proceduralmap."),
            _ => false,
        }
    }
}

/// What the page says of a game that takes a world in the game itself
pub fn takes_itself(game: &str) -> Option<&'static str> {
    (game == "satisfactory").then_some("Satisfactory takes a world itself: in the game open Server Manager, this server, Manage Saves, then Upload Save. Press Back up now first, so that the world it has now is kept.")
}

// files by where each is in what was picked, with its name there
type Picks = Vec<(usize, String)>;
// files read whole, by name
type Kept = Vec<(String, Vec<u8>)>;

// what the box takes back in (the runner's ARCHIVE_MAX), packed or not
const UPLOAD_MOST: u64 = 2 << 30;
const UPLOAD_FILES: usize = 100_000;

/// A world from another host, laid out as this game's server keeps it: into
/// `out`, the zip its box unpacks. `plays` says which world the
/// server plays. What is not the world is left behind
pub fn repack<R: std::io::Read + std::io::Seek, W: Write + std::io::Seek>(kind: Uploads, plays: &Plays, picked: R, out: W) -> Result<W, String> {
    repack_within(UPLOAD_MOST, kind, plays, picked, out)
}

fn repack_within<R: Read + Seek, W: Write + Seek>(most: u64, kind: Uploads, plays: &Plays, picked: R, out: W) -> Result<W, String> {
    let (picked, names) = Picked::zip(picked)?;
    picked.laid(most, kind, plays, &names, out)
}

/// What a person picked for a world, and each file in it by a number
enum Picked<R> {
    Zip(zip::ZipArchive<R>),
    /// a whole server as another host packs it (.tar.gz)
    Tar(R),
    Files(Vec<PathBuf>),
}

// of a server's own files kept beside a new world, each
const KEEP_MOST: u64 = 64 << 20;
const OUTSIDE: &str = "that zip holds a file outside its own folder";
const TOO_MANY: &str = "that zip holds too many files";
// a host's backup is read to its end at least once: not for ever
const TAR_MOST: u64 = 64 << 30;

fn untar<R: Read>(r: R) -> tar::Archive<std::io::Take<flate2::read::GzDecoder<R>>> {
    tar::Archive::new(flate2::read::GzDecoder::new(r).take(TAR_MOST))
}

fn odd_tar(e: std::io::Error) -> String {
    format!("that zip does not read: {e}")
}

impl<R: Read + Seek> Picked<R> {
    fn zip(picked: R) -> Result<(Picked<R>, Picks), String> {
        let odd = |e: zip::result::ZipError| format!("that zip does not read: {e}");
        let mut from = zip::ZipArchive::new(picked).map_err(odd)?;
        if from.len() > UPLOAD_FILES {
            return Err(TOO_MANY.into());
        }
        let mut names = Vec::new();
        for i in 0..from.len() {
            let e = from.by_index(i).map_err(odd)?;
            if e.is_dir() || e.is_symlink() {
                continue;
            }
            let name = e.name().map_err(odd)?.replace('\\', "/");
            if name.starts_with("__MACOSX/") {
                continue;
            }
            if !commonty_games_core::catalogue::is_inside(&name) {
                return Err(OUTSIDE.into());
            }
            names.push((i, name));
        }
        Ok((Picked::Zip(from), names))
    }

    fn tar(mut picked: R) -> Result<(Picked<R>, Picks), String> {
        let mut names = Vec::new();
        for (i, e) in untar(&mut picked).entries().map_err(odd_tar)?.enumerate() {
            let e = e.map_err(odd_tar)?;
            if i >= UPLOAD_FILES {
                return Err(TOO_MANY.into());
            }
            if !e.header().entry_type().is_file() {
                continue;
            }
            let path = e.path().map_err(odd_tar)?;
            let name = path.to_str().ok_or("that zip holds a name that can't be read")?;
            let name = name.strip_prefix("./").unwrap_or(name).to_string();
            if !commonty_games_core::catalogue::is_inside(&name) {
                return Err(OUTSIDE.into());
            }
            names.push((i, name));
        }
        Ok((Picked::Tar(picked), names))
    }

    /// The world in it laid out for the server, into the zip its box unpacks
    fn laid<W: Write + Seek>(self, most: u64, kind: Uploads, plays: &Plays, names: &Names, out: W) -> Result<W, String> {
        let odd = |e: zip::result::ZipError| format!("that zip does not read: {e}");
        let put = layout(kind, plays, names)?;
        let mut to = zip::ZipWriter::new(out);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
        if kind == Uploads::Rust {
            to.start_file("server/rust/cfg/server.cfg", opts).map_err(odd)?;
            to.write_all(RUST_CFG.as_bytes()).map_err(|e| e.to_string())?;
        }
        for (name, bytes) in plays.keep.iter().filter(|(n, _)| !put.iter().any(|(_, p)| p == n)) {
            to.start_file(name.clone(), opts).map_err(odd)?;
            to.write_all(bytes).map_err(|e| e.to_string())?;
        }
        let mut total = 0u64;
        let mut one = |name: String, from: &mut dyn Read| -> Result<(), String> {
            to.start_file(name, opts).map_err(odd)?;
            total += std::io::copy(&mut from.take(most - total + 1), &mut to).map_err(odd_tar)?;
            if total > most {
                return Err("that world is larger than 2 GB, the most a server takes".into());
            }
            Ok(())
        };
        match self {
            Picked::Zip(from) if matches!(put[..], [(WHOLE, _)]) => {
                // the picked zip is the save
                let mut picked = from.into_inner();
                picked.seek(std::io::SeekFrom::Start(0)).map_err(|e| e.to_string())?;
                one(put[0].1.clone(), &mut picked)?;
            }
            _ if matches!(put[..], [(WHOLE, _)]) => return Err("choose the save as Factorio keeps it, a .zip file".into()),
            Picked::Zip(mut from) => {
                for (i, name) in put {
                    one(name, &mut from.by_index(i).map_err(odd)?)?;
                }
            }
            Picked::Files(paths) => {
                for (i, name) in put {
                    let mut f = paths.get(i).ok_or("no such file").and_then(|p| std::fs::File::open(p).map_err(|_| "a file of that world can't be read: close the game first"))?;
                    one(name, &mut f)?;
                }
            }
            Picked::Tar(mut picked) => {
                picked.seek(std::io::SeekFrom::Start(0)).map_err(|e| e.to_string())?;
                let mut put: BTreeMap<usize, String> = put.into_iter().collect();
                for (i, e) in untar(picked).entries().map_err(odd_tar)?.enumerate() {
                    if put.is_empty() {
                        break;
                    }
                    let mut e = e.map_err(odd_tar)?;
                    if let Some(name) = put.remove(&i) {
                        one(name, &mut e)?;
                    }
                }
                if !put.is_empty() {
                    return Err("that zip changed while it was read".into());
                }
            }
        }
        packed(to.finish().map_err(odd)?, most)
    }
}

/// The files of what a person picked: one zip or host's backup is what it
/// holds; else the files and folders themselves
fn picked(kind: Uploads, paths: &[PathBuf]) -> Result<(Picked<std::fs::File>, Picks), String> {
    let word = |p: &Path| p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    let heart = |p: &Path| p.is_file() && kind.heart(&word(p));
    if let [one] = paths {
        let name = word(one).to_ascii_lowercase();
        let open = || std::fs::File::open(one).map_err(|e| e.to_string());
        if one.is_file() && !heart(one) {
            if name.ends_with(".zip") || name.ends_with(".mcworld") {
                return Picked::zip(open()?);
            }
            if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
                return Picked::tar(open()?);
            }
        }
    }
    files(kind, paths).map_err(in_files)
}

// the same words where no zip was picked
fn in_files(e: String) -> String {
    e.replace("zip the one you want", "choose the one you want").replace("zip its Cluster folder", "choose its Cluster folder")
        .replace("zip the folder named after the map, with the world's folder in it", "choose the world's folder where the game keeps it")
        .replace("in that zip", "in what you chose").replace("that zip", "what you chose")
}

fn files(kind: Uploads, paths: &[PathBuf]) -> Result<(Picked<std::fs::File>, Picks), String> {
    let word = |p: &Path| p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    // each with the name it goes by: a folder's own and the one it lies in
    // say which world and which map it is
    let mut left: Vec<(PathBuf, String)> = Vec::new();
    let mut add = |p: PathBuf, name: String| if !left.iter().any(|(q, _)| *q == p) { left.push((p, name)) };
    for p in paths {
        let p = if p.is_file() && kind.heart(&word(p)) { p.parent().unwrap_or(p) } else { p };
        let near = p.parent().map(word).filter(|n| !n.is_empty()).map_or(String::new(), |n| format!("{n}/"));
        if p.is_dir() {
            add(p.to_path_buf(), format!("{near}{}", word(p)));
            // a server's rules, from Zomboid/Server to Zomboid/Saves/Multiplayer/<name>
            if let Some(server) = p.ancestors().nth(3).filter(|_| kind == Uploads::Zomboid).map(|z| z.join("Server")) {
                for rules in ZOMBOID_RULES {
                    let name = format!("{}{rules}", word(p));
                    if server.join(&name).is_file() {
                        add(server.join(&name), format!("Server/{name}"));
                    }
                }
            }
            // Paper's other dimensions lie beside the world
            if kind == Uploads::Java {
                for more in ["_nether", "_the_end"] {
                    let name = format!("{}{more}", word(p));
                    let beside = p.with_file_name(&name);
                    if beside.is_dir() {
                        add(beside, format!("{near}{name}"));
                    }
                }
            }
            continue;
        }
        add(p.to_path_buf(), word(p));
        // the files that belong to one picked: Midgard.fwl to Midgard.db
        let name = word(p);
        let stem = name.split('.').next().unwrap_or_default();
        let Some(beside) = p.parent().filter(|_| !stem.is_empty()) else { continue };
        for e in std::fs::read_dir(beside).map_err(|e| format!("{}: {e}", beside.display()))?.take(UPLOAD_FILES) {
            let e = e.map_err(|e| format!("{}: {e}", beside.display()))?;
            let other = e.file_name().to_str().unwrap_or_default().to_string();
            if other.strip_prefix(stem).is_some_and(|r| r.starts_with(['.', '-', '_'])) && e.path().is_file() {
                add(e.path(), other);
            }
        }
    }
    let (mut at, mut names) = (Vec::new(), Vec::new());
    let mut seen = 0;
    while let Some((p, name)) = left.pop() {
        seen += 1;
        if seen > UPLOAD_FILES {
            return Err("that zip holds too many files: choose the world's own folder".into());
        }
        let odd = |e: std::io::Error| format!("{name}: {e}");
        let meta = std::fs::symlink_metadata(&p).map_err(odd)?;
        if meta.is_dir() {
            for e in std::fs::read_dir(&p).map_err(odd)? {
                let e = e.map_err(odd)?;
                if let Some(n) = e.file_name().to_str() {
                    left.push((e.path(), format!("{name}/{n}")));
                }
            }
        } else if meta.is_file() && commonty_games_core::catalogue::is_inside(&name) {
            names.push((at.len(), name));
            at.push(p);
        }
    }
    Ok((Picked::Files(at), names))
}

fn layout(kind: Uploads, plays: &Plays, names: &Names) -> Put {
    let world = plays.set.first().map_or("", String::as_str);
    match kind {
        Uploads::Java => java_world(names),
        Uploads::Bedrock => bedrock_world(world, names),
        Uploads::Valheim => valheim_world(world, names),
        Uploads::Terraria => terraria_world(&["wld"], world, names),
        Uploads::Modded => terraria_world(&["wld", "twld"], world, names),
        Uploads::Factorio => factorio_save(world, names),
        Uploads::Ark => ark_world("ShooterGame/Saved/SavedArks/", world, names),
        Uploads::Ascended => ark_world(&format!("ShooterGame/Saved/SavedArks/{world}/"), world, names),
        Uploads::Enshrouded => enshrouded_world(names),
        Uploads::Rust => rust_world(world, plays.set.get(1).map_or("", String::as_str), names),
        Uploads::Palworld => palworld_world(&plays.own, names),
        Uploads::SevenDays => seven_days_world(&plays.own, names),
        Uploads::Starve => starve_world(names),
        Uploads::Keeper => keeper_world(world, &plays.own, names),
        Uploads::Vintage => vintage_world(&plays.own, names),
        Uploads::Sons => sons_world(world, &plays.own, names),
        Uploads::Rising => rising_world(plays.at, &plays.own, names),
        Uploads::Zomboid => zomboid_world(plays, names),
    }
}

fn packed<W: std::io::Seek>(mut out: W, most: u64) -> Result<W, String> {
    if out.seek(std::io::SeekFrom::End(0)).map_err(|e| e.to_string())? > most {
        return Err("that world is larger than 2 GB, the most a server takes".into());
    }
    Ok(out)
}

type Names = [(usize, String)];
type Put = Result<Picks, String>;
// in place of a file's number: the zip itself
const WHOLE: usize = usize::MAX;

// a file's folder, with its last slash, and its name
fn split(n: &str) -> (&str, &str) {
    n.split_at(n.rfind('/').map_or(0, |i| i + 1))
}

// the folders that hold a file of that name, but for those inside another
// (a backup in a world is part of it, not another), nearest the top first
fn folders_with<'a>(names: &'a Names, file: &str) -> Vec<&'a str> {
    let mut dirs: Vec<&str> = names.iter().map(|(_, n)| split(n)).filter(|(_, f)| *f == file).map(|(d, _)| d).collect();
    dirs.sort_by_key(|d| d.len());
    let mut out: Vec<&str> = Vec::new();
    for d in dirs {
        if !out.iter().any(|w| d.starts_with(w)) {
            out.push(d);
        }
    }
    out
}

fn the_one<T: Copy>(found: &[T], none: &str) -> Result<T, String> {
    match found {
        [] => Err(none.into()),
        [one] => Ok(*one),
        _ => Err("that zip holds more than one world: zip the one you want".into()),
    }
}

// a folder's files, all of them, into another
fn moved(names: &Names, from: &str, to: &str) -> Picks {
    names.iter().filter_map(|(i, n)| n.strip_prefix(from).map(|rest| (*i, format!("{to}{rest}")))).collect()
}

fn bedrock_world(world: &str, names: &Names) -> Put {
    let worlds: Vec<&str> = folders_with(names, "level.dat").into_iter().filter(|d| names.iter().any(|(_, n)| *n == format!("{d}db/CURRENT"))).collect();
    let from = the_one(&worlds, "no Minecraft Bedrock world in that zip: it holds no level.dat with a db folder beside it")?;
    Ok(moved(names, from, &format!("worlds/{world}/")))
}

// what the game writes into every save
fn is_factorio(names: &Names) -> bool {
    names.iter().any(|(_, n)| matches!(n.split_once('/'), Some((_, "level.dat" | "level.dat0" | "level-init.dat"))))
}

// the picked zip is the save, or holds it as the zip it is
fn factorio_save(world: &str, names: &Names) -> Put {
    let to = format!("saves/{world}.zip");
    if is_factorio(names) {
        return Ok(vec![(WHOLE, to)]);
    }
    let saves: Vec<&(usize, String)> = names.iter().filter(|(_, n)| n.ends_with(".zip") && !split(n).1.starts_with("_autosave")).collect();
    let named: Vec<&(usize, String)> = saves.iter().copied().filter(|(_, n)| split(n).1.strip_suffix(".zip") == Some(world)).collect();
    let one = the_one(if named.len() == 1 { &named } else { &saves }, "no Factorio save in that zip: pick the save's own .zip")?;
    Ok(vec![(one.0, to)])
}

fn ark_maps(names: &Names) -> Vec<(&str, &str)> {
    // the game's own copies carry a date: TheIsland_01.02.2026_03.04.05.ark
    let mut maps: Vec<(&str, &str)> = names.iter().map(|(_, n)| split(n)).filter_map(|(d, f)| f.strip_suffix(".ark").filter(|m| !m.contains('.')).map(|m| (d, m))).collect();
    maps.sort_by_key(|(d, _)| d.len());
    maps
}

fn ark_world(to: &str, map: &str, names: &Names) -> Put {
    let maps = ark_maps(names);
    let Some((from, _)) = maps.iter().find(|(_, m)| *m == map) else {
        return Err(match maps.first() {
            Some((_, other)) => format!("that world is on the map {other}, and this server plays {map}: set its Server Map to {other} under Settings, then upload it again"),
            None => format!("no ARK world in that zip: it holds no {map}.ark"),
        });
    };
    let of_it = |f: &str| f == format!("{map}.ark") || [".arkprofile", ".arktribe", ".arktributetribe"].iter().any(|e| f.ends_with(e));
    Ok(names.iter().filter(|(_, n)| split(n).0 == *from && of_it(split(n).1)).map(|(i, n)| (*i, format!("{to}{}", split(n).1))).collect())
}

fn enshrouded_world(names: &Names) -> Put {
    // 3ad85aea, 3ad85aea-1, 3ad85aea-index, 3ad85aea_info, 3ad85aea_info-1
    let digits = |f: &str| -> Option<String> {
        let (id, rest) = f.split_at_checked(8)?;
        let rest = rest.strip_prefix("_info").unwrap_or(rest);
        let tail = rest.is_empty() || rest.strip_prefix('-').is_some_and(|r| r == "index" || (!r.is_empty() && r.bytes().all(|b| b.is_ascii_digit())));
        (tail && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())).then(|| id.to_string())
    };
    let mut worlds: Vec<(&str, String)> = names.iter().map(|(_, n)| split(n)).filter_map(|(d, f)| digits(f).map(|id| (d, id))).collect();
    worlds.sort();
    worlds.dedup();
    let servers: Vec<usize> = (0..worlds.len()).filter(|i| worlds[*i].1 == ENSHROUDED).collect();
    let all: Vec<usize> = (0..worlds.len()).collect();
    let (from, id) = &worlds[the_one(if servers.len() == 1 { &servers } else { &all }, "no Enshrouded world in that zip: its files are named by eight digits, as 3ad85aea")?];
    Ok(names.iter().filter(|(_, n)| split(n).0 == *from && digits(split(n).1).as_ref() == Some(id)).map(|(i, n)| (*i, format!("savegame/{ENSHROUDED}{}", &split(n).1[8..]))).collect())
}

fn rust_saves(names: &Names) -> Vec<(&str, &str, &str)> {
    let mut saves: Vec<(&str, &str, &str)> = names.iter().map(|(_, n)| split(n)).filter_map(|(d, f)| {
        let mut p = f.strip_prefix("proceduralmap.")?.strip_suffix(".sav")?.split('.');
        Some((d, p.next()?, p.next()?))
    }).collect();
    saves.sort_by_key(|(d, ..)| d.len());
    saves
}

fn rust_world(size: &str, seed: &str, names: &Names) -> Put {
    let saves = rust_saves(names);
    let Some((from, ..)) = saves.iter().find(|(_, z, s)| (*z, *s) == (size, seed)) else {
        return Err(match saves.first() {
            Some((_, z, s)) => format!("that world has the size {z} and the seed {s}: set World Size to {z} and World Seed to {s} under Settings, then upload it again"),
            None => "no Rust world in that zip: it holds no proceduralmap file that ends in .sav".into(),
        });
    };
    let map = format!("proceduralmap.{size}.{seed}.");
    let of_it = |f: &str| (f.starts_with(&map) && (f.ends_with(".sav") || f.ends_with(".map"))) || (f.starts_with("player.") && f.contains(".db"));
    Ok(names.iter().filter(|(_, n)| split(n).0 == *from && of_it(split(n).1)).map(|(i, n)| (*i, format!("server/rust/{}", split(n).1))).collect())
}

// where the server's own world lies, by its newest backup
fn own_place<'a>(own: &'a [String], file: &str) -> Result<&'a str, String> {
    let mut dirs: Vec<&str> = own.iter().map(|n| split(n)).filter(|(_, f)| *f == file).map(|(d, _)| d).collect();
    dirs.sort_by_key(|d| d.len());
    dirs.first().copied().ok_or_else(|| NO_WORLD_YET.into())
}

const NO_WORLD_YET: &str = "the server's newest backup holds no world yet: let it run, back it up, then upload";

// .../Master/save/ and .../Caves/save/, of each the world's own files: which
// mods a save knows and what a player's own game keeps stay behind
fn starve_world(names: &Names) -> Put {
    let of_it = |n: &str| n == "save/shardindex" || n == "save/saveindex" || n.starts_with("save/session/");
    let begins = |d: &str| names.iter().any(|(_, n)| n.strip_prefix(d).is_some_and(|r| r == "save/shardindex" || r == "save/saveindex"));
    let mut worlds: Vec<&str> = names.iter().filter_map(|(_, n)| n.find("Master/save/").filter(|at| *at == 0 || n[..*at].ends_with('/')).map(|at| &n[..at])).collect();
    worlds.sort_unstable();
    worlds.dedup();
    worlds.retain(|d| begins(&format!("{d}Master/")));
    let from = the_one(&worlds, "no Don't Starve Together world in that zip: zip its Cluster folder, with the folder Master in it")?;
    let mut put = Vec::new();
    for part in ["Master/", "Caves/"] {
        put.extend(moved(names, &format!("{from}{part}"), "").into_iter().filter(|(_, n)| of_it(n)).map(|(i, n)| (i, format!("DoNotStarveTogether/config/server/{part}{n}"))));
    }
    if !put.iter().any(|(_, n)| n.contains("/Master/save/session/")) {
        return Err("that zip holds no saved day of its world: its folder Master/save/session is empty".into());
    }
    Ok(put)
}

fn keeper_world(index: &str, own: &[String], names: &Names) -> Put {
    let file = format!("{index}.world.gzip");
    let to = own_place(own, &file)?;
    let numbered = |f: &str| f.strip_suffix(".world.gzip").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let all: Vec<usize> = names.iter().filter(|(_, n)| numbered(split(n).1)).map(|(i, _)| *i).collect();
    let same: Vec<usize> = names.iter().filter(|(_, n)| split(n).1 == file).map(|(i, _)| *i).collect();
    let one = the_one(if same.is_empty() { &all } else { &same }, "no Core Keeper world in that zip: it holds no file such as 0.world.gzip")?;
    Ok(vec![(one, format!("{to}{file}"))])
}

fn vintage_world(own: &[String], names: &Names) -> Put {
    // the game's copies lie in BackupSaves
    let saves = |n: &str| n.ends_with(".vcdbs") && !split(n).0.ends_with("BackupSaves/");
    let mut ours: Vec<&str> = own.iter().map(String::as_str).filter(|n| saves(n) && split(n).0.ends_with("/Saves/")).collect();
    if ours.len() > 1 {
        ours.retain(|n| split(n).1 == "default.vcdbs");
    }
    let to = match ours[..] {
        [one] => one,
        _ if own.iter().any(|n| saves(n)) => return Err("the server has more than one world, and does not say which it plays".into()),
        _ => return Err(NO_WORLD_YET.into()),
    };
    let theirs: Vec<&(usize, String)> = names.iter().filter(|(_, n)| saves(n)).collect();
    let (one, from) = the_one(&theirs, "no Vintage Story world in that zip: it holds no file that ends in .vcdbs")?;
    let mut put = vec![(*one, to.to_string())];
    // what a server that was not stopped had not yet written into it
    put.extend(["-wal", "-journal"].iter().filter_map(|e| names.iter().find(|(_, n)| *n == format!("{from}{e}")).map(|(i, _)| (*i, format!("{to}{e}")))));
    Ok(put)
}

// a save's number, and what follows it: AutoSave_12.save.gz
fn autosave(f: &str) -> Option<(u64, &str)> {
    let (n, end) = f.strip_prefix("AutoSave_")?.split_once('.')?;
    matches!(end, "save" | "save.gz").then(|| n.parse().ok().map(|n| (n, end))).flatten()
}

fn rising_world(at: u64, own: &[String], names: &Names) -> Put {
    // .../Saves/v4/<world>/: the number is the game's way to keep saves
    let version = |d: &str| d.trim_end_matches('/').rsplit('/').nth(1).and_then(|v| v.strip_prefix('v')?.parse::<u64>().ok());
    let mut ours: Vec<(Option<u64>, &str)> = own.iter().map(|n| split(n)).filter(|(_, f)| autosave(f).is_some()).map(|(d, _)| (version(d), d)).collect();
    ours.sort_unstable();
    ours.dedup();
    let Some((kept, to)) = ours.last().copied() else { return Err(NO_WORLD_YET.into()) };
    if ours.iter().filter(|(v, _)| *v == kept).count() > 1 {
        return Err("the server has more than one world, and does not say which it plays".into());
    }
    let mut worlds: Vec<&str> = names.iter().map(|(_, n)| split(n)).filter(|(_, f)| autosave(f).is_some()).map(|(d, _)| d).collect();
    worlds.sort_unstable();
    worlds.dedup();
    let from = the_one(&worlds, "no V Rising world in that zip: it holds no file such as AutoSave_12.save.gz")?;
    match (version(from), kept) {
        (Some(theirs), Some(ours)) if theirs != ours => return Err(format!("that world was saved by another version of V Rising (v{theirs}), and this server keeps v{ours}")),
        _ => {}
    }
    let last = names.iter().filter(|(_, n)| split(n).0 == from).filter_map(|(i, n)| autosave(split(n).1).map(|(n, end)| (n, *i, end))).max();
    let (_, i, end) = last.ok_or("no V Rising world in that zip")?;
    // the box puts it beside the server's own saves, which go on being made
    // until then: seconds pass faster than a server saves, so a number made of
    // them comes after all of its own, those since an earlier upload too
    let most = own.iter().map(|n| split(n)).filter(|(d, _)| *d == to).filter_map(|(_, f)| autosave(f)).map(|(n, _)| n).max().unwrap_or(0);
    let number = at.saturating_sub(RISING_FROM).max(most + 100_000);
    let mut put = vec![(i, format!("{to}AutoSave_{number}.{end}"))];
    put.extend(names.iter().filter(|(_, n)| split(n).0 == from && matches!(split(n).1, "SessionId.json" | "StartDate.json")).map(|(i, n)| (*i, format!("{to}{}", split(n).1))));
    Ok(put)
}

// the start of 2026: the numbers stay small
const RISING_FROM: u64 = 1_767_225_600;

fn sons_world(slot: &str, own: &[String], names: &Names) -> Put {
    let of_slot: Vec<String> = own.iter().filter(|n| split(n).0.ends_with(&format!("/{slot}/"))).cloned().collect();
    let to = own_place(&of_slot, "SaveData.zip")?;
    let kind = |d: &str, k: &str| d.split('/').any(|p| p.eq_ignore_ascii_case(k));
    // what a player of someone else's world keeps of it is not the world
    let all: Vec<&str> = folders_with(names, "SaveData.zip").into_iter().filter(|d| !kind(d, "MultiplayerClient")).collect();
    let shared: Vec<&str> = all.iter().copied().filter(|d| !kind(d, "SinglePlayer")).collect();
    if shared.is_empty() && !all.is_empty() {
        return Err("that world was played alone: open it in the game as a multiplayer game, save it there, then upload that save".into());
    }
    let from = the_one(&shared, "no Sons of the Forest world in that zip: it holds no SaveData.zip")?;
    Ok(moved(names, from, to))
}

fn palworld_world(own: &[String], names: &Names) -> Put {
    let to = own_place(own, "Level.sav")?;
    let from = the_one(&folders_with(names, "Level.sav"), "no Palworld world in that zip: it holds no Level.sav")?;
    // the game's own copies stay behind
    Ok(moved(names, from, "").into_iter().filter(|(_, n)| !n.starts_with("backup/")).map(|(i, n)| (i, format!("{to}{n}"))).collect())
}

fn seven_days_world(own: &[String], names: &Names) -> Put {
    let to = own_place(own, "main.ttw")?;
    // .../<map>/<game>/
    let map = |d: &str| d.trim_end_matches('/').rsplit('/').nth(1).map(str::to_string);
    let from = the_one(&folders_with(names, "main.ttw"), "no 7 Days to Die world in that zip: it holds no main.ttw")?;
    let (Some(theirs), Some(ours)) = (map(from), map(to)) else {
        return Err("that zip does not say the world's map: zip the folder named after the map, with the world's folder in it".into());
    };
    if theirs != ours {
        return Err(format!("that world is on the map {theirs}, and this server plays {ours}"));
    }
    Ok(moved(names, from, to))
}

// the one folder with level.dat (vanilla), or it and its _nether and
// _the_end beside it (Paper), as world, world_nether and world_the_end
fn java_world(names: &Names) -> Put {
    let worlds = folders_with(names, "level.dat");
    let dimension = |d: &str| d.ends_with("_nether/") || d.ends_with("_the_end/");
    let mains: Vec<&str> = worlds.iter().copied().filter(|d| !dimension(d)).collect();
    let main = the_one(&mains, "no Minecraft world in that zip: it holds no level.dat")?;
    let base = main.trim_end_matches('/');
    let mut into = vec![(main.to_string(), "world/")];
    if !base.is_empty() {
        into.push((format!("{base}_nether/"), "world_nether/"));
        into.push((format!("{base}_the_end/"), "world_the_end/"));
    }
    Ok(names.iter().filter_map(|(i, n)| into.iter().find_map(|(from, to)| n.strip_prefix(from.as_str()).map(|rest| (*i, format!("{to}{rest}"))))).collect())
}

const VALHEIM: &str = ".config/unity3d/IronGate/Valheim/worlds_local";

// each world and the folder it lies in, nearest the top first: since 1.0 a
// folder named after it (_main.3.fwl2, _main.3.db2 and its chunks), before
// two files, which the game turns into such a folder as it starts. The game's
// own copies are not taken for worlds
fn valheim_worlds(names: &Names) -> Vec<(&str, &str)> {
    let last = |d: &str| d.trim_end_matches('/').rsplit('/').next().unwrap_or_default().len();
    let mut all: Vec<(&str, &str)> = Vec::new();
    for (d, f) in names.iter().map(|(_, n)| split(n)) {
        let world = if f.ends_with(".fwl2") {
            (d, &d[d.len().saturating_sub(last(d) + 1)..d.len().saturating_sub(1)])
        } else if let Some(stem) = f.strip_suffix(".fwl").filter(|s| names.iter().any(|(_, n)| n.strip_prefix(d) == Some(&format!("{s}.db")))) {
            (d, stem)
        } else {
            continue;
        };
        if !world.1.contains("_backup") && !all.contains(&world) {
            all.push(world);
        }
    }
    all.sort_by_key(|(d, _)| d.matches('/').count());
    all
}

fn valheim_world(world: &str, names: &Names) -> Put {
    let all = valheim_worlds(names);
    let Some((dir, name)) = all.iter().find(|(_, w)| *w == world).or(match &all[..] {
        // a folder's files without the folder: which world only the server says
        [one] if one.1.is_empty() => Some(one),
        _ => None,
    }) else {
        return Err(match all.first() {
            Some((_, other)) => format!("that world is called {other}, and this server plays {world}: set its world name to {other} under Settings, then upload it again"),
            None => format!("no world in that zip: it holds no folder with a file that ends in .fwl2, and no {world}.db and {world}.fwl"),
        });
    };
    let folder = names.iter().any(|(_, n)| split(n).0 == *dir && n.ends_with(".fwl2"));
    if folder {
        return Ok(moved(names, dir, &format!("{VALHEIM}/{world}/")));
    }
    Ok(["db", "fwl"].iter().filter_map(|e| names.iter().find(|(_, n)| *n == format!("{dir}{name}.{e}")).map(|(i, _)| (*i, format!("{VALHEIM}/{world}.{e}")))).collect())
}

// the world named as the server's, else the only one, which takes its name:
// the game goes by the file's
fn terraria_world(files: &[&str], world: &str, names: &Names) -> Put {
    let mut found: Vec<(&str, &str)> = names.iter().map(|(_, n)| split(n)).filter_map(|(d, f)| f.strip_suffix(".wld").map(|s| (d, s))).collect();
    found.sort_by_key(|(d, _)| d.len());
    let named = found.iter().find(|(_, s)| *s == world).copied();
    let all: Vec<(&str, &str)> = found.into_iter().filter(|(_, s)| !s.contains("_backup")).collect();
    let (dir, stem) = match named {
        Some(w) => w,
        None => the_one(&all, "no Terraria world in that zip: it holds no file that ends in .wld")?,
    };
    Ok(files.iter().filter_map(|e| names.iter().find(|(_, n)| *n == format!("{dir}{stem}.{e}")).map(|(i, _)| (*i, format!("saves/Worlds/{world}.{e}")))).collect())
}

// either marks a world's folder
const ZOMBOID: &[&str] = &["map_meta.bin", "map_ver.bin"];
const ZOMBOID_RULES: &[&str] = &["_SandboxVars.lua", "_spawnregions.lua", "_spawnpoints.lua"];
const ZOMBOID_SAVES: &str = ".cache/Saves/Multiplayer/";
// the name of the world the server plays (the runner's spec::named_worlds)
const ZOMBOID_MARK: &str = ".cache/Server/.commonty-world";

// the world by the name the server's own has, whose settings, mods and
// accounts stay; the rules the other was played by come along where they lie
// beside it
fn zomboid_world(plays: &Plays, names: &Names) -> Put {
    let mut ours: Vec<&str> = plays.own.iter().filter_map(|n| n.strip_prefix(ZOMBOID_SAVES)?.split_once('/').map(|(w, _)| w)).collect();
    ours.sort_unstable();
    ours.dedup();
    let mark = plays.keep.iter().find(|(n, _)| n == ZOMBOID_MARK).and_then(|(_, b)| std::str::from_utf8(b).ok());
    let to = match (ours.iter().find(|w| Some(**w) == mark), &ours[..]) {
        (Some(w), _) | (None, [w]) => *w,
        (None, []) => return Err(NO_WORLD_YET.into()),
        _ => return Err("the server has more than one world, and does not say which it plays".into()),
    };
    let mut worlds: Vec<&str> = ZOMBOID.iter().flat_map(|f| folders_with(names, f)).filter(|d| !d.ends_with("_player/")).collect();
    worlds.sort_unstable();
    worlds.dedup();
    let from = the_one(&worlds, "no Project Zomboid world in that zip: it holds no map_meta.bin")?;
    let mut put = moved(names, from, &format!("{ZOMBOID_SAVES}{to}/"));
    let theirs = from.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    for rules in ZOMBOID_RULES {
        if let Some((i, _)) = names.iter().find(|(_, n)| split(n).1 == format!("{theirs}{rules}")).filter(|_| !theirs.is_empty()) {
            put.push((*i, format!(".cache/Server/{to}{rules}")));
        }
    }
    Ok(put)
}

impl Games {
    // the files of a server's newest backup, and of a Project Zomboid
    // server's what is its own beside its world: its settings and accounts
    fn own_world(&self, src: &dyn Source, k: &Known, kind: Uploads) -> Result<(Vec<String>, Kept), String> {
        let carrier = k.carrier.ok_or("the app has not found its box yet")?;
        let list = src.ask(&carrier, &box_ask(&k.node, json!({ "do": "backups" })), LOOK_WAIT)?;
        let (save, ..) = to_take(&list, &Index::default()).ok_or("back up the server first, then upload: its own world says where one lies")?;
        let part = Part::new(&src.scratch()?, &format!("{}.own", k.id))?;
        let mut f = std::fs::File::create(&part.0).map_err(|e| e.to_string())?;
        fetch(src, &carrier, k, save, &mut f)?;
        drop(f);
        let odd = |e: String| format!("the server's newest backup does not read: {e}");
        let mut z = zip::ZipArchive::new(std::fs::File::open(&part.0).map_err(|e| e.to_string())?).map_err(|e| odd(e.to_string()))?;
        let names: Vec<String> = z.file_names().filter_map(|n| n.ok().map(|n| n.to_string())).collect();
        let mut keep = Vec::new();
        for n in names.iter().filter(|n| kind == Uploads::Zomboid && !n.ends_with('/') && [".cache/Server/", ".cache/db/"].iter().any(|d| n.starts_with(d))) {
            let mut bytes = Vec::new();
            let e = z.by_name(n).map_err(|e| odd(e.to_string()))?;
            e.take(KEEP_MOST + 1).read_to_end(&mut bytes).map_err(|e| odd(e.to_string()))?;
            if bytes.len() as u64 > KEEP_MOST {
                return Err("the server's own settings are too large to keep beside another world".into());
            }
            keep.push((n.clone(), bytes));
        }
        Ok((names, keep))
    }

    /// What was dropped on the window is asked about first (`ask`: its name),
    /// and put on once the page comes back with the person's yes (`over`)
    pub(crate) fn world_dropped(&'static self, src: &Arc<dyn Source>, id: &str, over: bool) -> Result<Value, String> {
        // apart from a mod that waits for its own answer
        let waits = format!("{id} world");
        if over {
            let paths = src.asked(&waits);
            return if paths.is_empty() { Err("add the world again: this waited too long".into()) } else { self.upload(src, id, &paths) };
        }
        let paths = src.dropped();
        let Some(first) = paths.first() else { return Ok(json!({})) };
        let mut name = first.file_name().and_then(|n| n.to_str()).unwrap_or("this").to_string();
        if paths.len() > 1 {
            name = format!("{name} and {} more", paths.len() - 1);
        }
        src.ask_first(&waits, paths);
        Ok(json!({ "ask": name }))
    }

    /// A world from elsewhere, from the files, folder or zip the person picked: kept in
    /// the server's storage and put on the server as a roll back is (the
    /// world it had stays as a save). It counts among the server's worlds
    /// once it is on
    pub fn upload(&'static self, src: &Arc<dyn Source>, id: &str, paths: &[PathBuf]) -> Result<Value, String> {
        let k = self.known(&**src, id)?;
        k.entry.as_ref().ok_or("only the server's owner may")?;
        let games = catalogue();
        let game = games.game(&k.game);
        let kind = Uploads::of(&k.game).ok_or("this game takes no uploaded world")?;
        let mut plays = Plays { at: src.now(), ..Plays::default() };
        if !kind.settings().is_empty() {
            let heard = self.settings_heard(&**src, id);
            if heard.is_null() {
                return Err("the server has not said its settings yet: try again in a moment".into());
            }
            for var in kind.settings() {
                let default = game.and_then(|g| g.settings.iter().find(|s| s.var == *var)).map(|s| s.default.clone()).unwrap_or_default();
                plays.set.push(heard["settings"][var].as_str().filter(|w| !w.is_empty()).map_or(default, str::to_string));
            }
        }
        if kind.by_own() {
            (plays.own, plays.keep) = self.own_world(&**src, &k, kind)?;
        }
        if !self.roll_start(&**src, id) {
            return Err("a roll back of it is under way".into());
        }
        let kept = (|| {
            let part = src.scratch()?.join(format!("{}.upload.part", k.id));
            let (from, names) = picked(kind, paths)?;
            let files = matches!(from, Picked::Files(_));
            let made = std::fs::File::create(&part).map_err(|e| e.to_string()).and_then(|out| from.laid(UPLOAD_MOST, kind, &plays, &names, out).map_err(|e| if files { in_files(e) } else { e }));
            let kept = made.and_then(|f| {
                let bytes = f.metadata().map_err(|e| e.to_string())?.len();
                f.sync_all().map_err(|e| e.to_string())?;
                drop(f);
                Ok((src.store_put(&world_path(&k.id), &part)?, bytes))
            });
            let _ = std::fs::remove_file(&part);
            kept
        })();
        let (version, bytes): (String, u64) = match kept {
            Ok(x) => x,
            Err(e) => {
                self.roll_end(&**src, id, None);
                return Err(e);
            }
        };
        let (s, id) = (src.clone(), id.to_string());
        src.later(Box::new(move || {
            let r = self.rolled(&*s, &k, Ok((id.clone(), version.clone()))).and_then(|()| {
                    let mut index = read_index(&*s, &id)?.unwrap_or_default();
                    index.name = k.name.clone();
                    index.game = k.game.clone();
                    // no box's backup: save 0
                    add_world(&mut index, World { version, save: 0, at: s.now(), bytes, without_mods: false });
                    write_index(&*s, &id, &index)
                });
            self.roll_end(&*s, &id, r.err());
        }));
        Ok(json!({ "rolling": true }))
    }
}

// the worlds kept that storage still has, newest first
fn shown(i: &Index, live: &[String], from: &str) -> Vec<Value> {
    let mut w: Vec<&World> = i.worlds.iter().filter(|w| w.bytes != EMPTY_ZIP && live.contains(&w.version)).collect();
    w.sort_by_key(|w| std::cmp::Reverse((w.at, w.save)));
    w.iter().map(|w| json!({ "version": w.version, "at": w.at, "bytes": w.bytes, "from": from, "without_mods": w.without_mods })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_accounts_guests::access::Place;

    fn index(worlds: &[(u64, u64)]) -> Index {
        Index { worlds: worlds.iter().map(|(save, at)| World { version: format!("1:{save}"), save: *save, at: *at, bytes: 1, without_mods: false }).collect(), ..Index::default() }
    }

    fn zip_of(names: &[&str]) -> std::io::Cursor<Vec<u8>> {
        zip_with(&names.iter().map(|n| (*n, "x")).collect::<Vec<_>>())
    }

    fn zip_with(files: &[(&str, &str)]) -> std::io::Cursor<Vec<u8>> {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (n, holds) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(holds.as_bytes()).unwrap();
        }
        let mut c = z.finish().unwrap();
        c.set_position(0);
        c
    }

    fn laid(kind: Uploads, names: &[&str]) -> Result<Vec<String>, String> {
        let own = [".local/share/7DaysToDie/Saves/Navezgane/My Game/main.ttw", "Pal/Saved/SaveGames/0/AB12/Level.sav", "Pal/Saved/SaveGames/0/AB12/backup/world/1/Level.sav"];
        let plays = Plays { set: if kind == Uploads::Rust { vec!["4000".into(), "77".into()] } else { vec!["Midgard".into()] }, own: own.map(String::from).to_vec(), ..Plays::default() };
        let out = repack(kind, &plays, zip_of(names), std::io::Cursor::new(Vec::new()))?;
        let mut got: Vec<String> = zip::ZipArchive::new(out).unwrap().file_names().map(|n| n.unwrap().to_string()).collect();
        got.sort();
        Ok(got)
    }

    fn laid_as(kind: Uploads, set: &[&str], own: &[&str], names: &[&str]) -> Result<Vec<String>, String> {
        let plays = Plays { set: set.iter().map(|s| s.to_string()).collect(), own: own.iter().map(|s| s.to_string()).collect(), at: RISING_FROM + 5_000_000, ..Plays::default() };
        let out = repack(kind, &plays, zip_of(names), std::io::Cursor::new(Vec::new()))?;
        let mut got: Vec<String> = zip::ZipArchive::new(out).unwrap().file_names().map(|n| n.unwrap().to_string()).collect();
        got.sort();
        Ok(got)
    }

    // however another host wrapped it, a world lands where the server reads
    // it, and a zip that holds none of it is refused
    #[test]
    fn an_uploaded_world_is_laid_out_for_the_game() {
        let mc = |names: &[&str]| laid(Uploads::Java, names);
        assert_eq!(mc(&["world/level.dat", "world_nether/a", "server.jar"]).unwrap(), ["world/level.dat", "world_nether/a"]);
        assert_eq!(mc(&["level.dat", "region/r.0.0.mca"]).unwrap(), ["world/level.dat", "world/region/r.0.0.mca"]);
        assert_eq!(mc(&["My World/level.dat", "My World/old/level.dat", "__MACOSX/x", "readme.txt"]).unwrap(), ["world/level.dat", "world/old/level.dat"]);
        assert_eq!(
            mc(&["b/survival/level.dat", "b/survival_nether/level.dat", "b/survival_the_end/r"]).unwrap(),
            ["world/level.dat", "world_nether/level.dat", "world_the_end/r"]
        );
        assert!(mc(&["a/level.dat", "b/level.dat"]).unwrap_err().contains("more than one"));
        assert!(mc(&["photos/a.png"]).unwrap_err().contains("level.dat"));
        let at = |n: &str| format!(".config/unity3d/IronGate/Valheim/worlds_local/{n}");
        let v = |names: &[&str]| laid(Uploads::Valheim, names);
        assert_eq!(
            v(&["x/worlds/Midgard.db", "x/worlds/Midgard.fwl", "x/worlds/Midgard_backup_auto-1.db", "x/adminlist.txt"]).unwrap(),
            [at("Midgard.db"), at("Midgard.fwl")]
        );
        assert!(v(&["Asgard.db", "Asgard.fwl"]).unwrap_err().contains("called Asgard"));
        assert!(v(&["Midgard.db"]).unwrap_err().contains("Midgard.fwl"));
        assert_eq!(laid(Uploads::Terraria, &["Worlds/Midgard.wld", "Players/a.plr"]).unwrap(), ["saves/Worlds/Midgard.wld"]);
        assert_eq!(laid(Uploads::Modded, &["Midgard.wld", "Midgard.twld"]).unwrap(), ["saves/Worlds/Midgard.twld", "saves/Worlds/Midgard.wld"]);
    }

    // every other game's world lands under what its server plays, is told from
    // another game's, and says what to change where it does not fit
    #[test]
    fn each_games_world_is_its_own() {
        use Uploads::*;
        let bedrock = ["My World/level.dat", "My World/db/CURRENT", "My World/db/000005.ldb"];
        assert_eq!(laid(Bedrock, &bedrock).unwrap(), ["worlds/Midgard/db/000005.ldb", "worlds/Midgard/db/CURRENT", "worlds/Midgard/level.dat"]);
        assert_eq!(laid(Bedrock, &["level.dat", "db/CURRENT"]).unwrap(), ["worlds/Midgard/db/CURRENT", "worlds/Midgard/level.dat"]);
        assert!(laid(Bedrock, &["world/level.dat", "world/region/r.0.0.mca"]).unwrap_err().contains("Bedrock"));

        assert_eq!(laid(Factorio, &["old/level.dat0", "old/control.lua"]).unwrap(), ["saves/Midgard.zip"]);
        assert_eq!(laid(Factorio, &["saves/_autosave1.zip", "saves/base.zip"]).unwrap(), ["saves/Midgard.zip"]);
        assert!(laid(Factorio, &["a.zip", "b.zip"]).unwrap_err().contains("more than one"));
        assert!(laid(Factorio, &["readme.txt"]).unwrap_err().contains("no Factorio save"));

        let ark = ["SavedArks/Midgard.ark", "SavedArks/Midgard_01.02.2026_03.04.05.ark", "SavedArks/7656.arkprofile", "SavedArks/9.arktribe", "Config/a.ini"];
        assert_eq!(laid(Ark, &ark).unwrap(), ["7656.arkprofile", "9.arktribe", "Midgard.ark"].map(|f| format!("ShooterGame/Saved/SavedArks/{f}")));
        assert_eq!(laid(Ascended, &ark[..1]).unwrap(), ["ShooterGame/Saved/SavedArks/Midgard/Midgard.ark"]);
        assert!(laid(Ark, &["Ragnarok.ark"]).unwrap_err().contains("set its Server Map to Ragnarok"));

        assert_eq!(laid(Enshrouded, &["s/5a5b5c5d", "s/5a5b5c5d-1", "s/5a5b5c5d-index", "s/5a5b5c5d_info", "s/characters"]).unwrap(), ["", "-1", "-index", "_info"].map(|e| format!("savegame/3ad85aea{e}")));
        assert_eq!(laid(Enshrouded, &["5a5b5c5d", "3ad85aea"]).unwrap(), ["savegame/3ad85aea"]);
        assert!(laid(Enshrouded, &["5a5b5c5d", "6a5b5c5d"]).unwrap_err().contains("more than one"));

        let rust = ["rust/proceduralmap.4000.77.260.sav", "rust/proceduralmap.4000.77.260.sav.1", "rust/proceduralmap.4000.77.260.map", "rust/player.deaths.5.db", "rust/cfg/users.cfg"];
        assert_eq!(laid(Rust, &rust).unwrap(), ["cfg/server.cfg", "player.deaths.5.db", "proceduralmap.4000.77.260.map", "proceduralmap.4000.77.260.sav"].map(|f| format!("server/rust/{f}")));
        assert!(laid(Rust, &["proceduralmap.3500.9.260.sav"]).unwrap_err().contains("World Seed to 9"));

        assert_eq!(laid(Palworld, &["FFEE/Level.sav", "FFEE/Players/1.sav", "FFEE/backup/world/1/Level.sav"]).unwrap(), ["Level.sav", "Players/1.sav"].map(|f| format!("Pal/Saved/SaveGames/0/AB12/{f}")));
        assert_eq!(laid(SevenDays, &["Saves/Navezgane/Ours/main.ttw", "Saves/Navezgane/Ours/Region/r.7rg"]).unwrap(), ["Region/r.7rg", "main.ttw"].map(|f| format!(".local/share/7DaysToDie/Saves/Navezgane/My Game/{f}")));
        assert!(laid(SevenDays, &["Pregen06k/Ours/main.ttw"]).unwrap_err().contains("on the map Pregen06k"));
        assert!(laid(SevenDays, &["main.ttw"]).unwrap_err().contains("named after the map"));

        // the files of the games below are as their guides name them
        let dst = ["Cluster_1/cluster.ini", "Cluster_1/Master/server.ini", "Cluster_1/Master/save/shardindex", "Cluster_1/Master/save/modindex", "Cluster_1/Master/save/session/AB/0000000002", "Cluster_1/Caves/save/shardindex", "Cluster_1/Caves/save/session/CD/0000000002"];
        assert_eq!(
            laid(Starve, &dst).unwrap(),
            ["Caves/save/session/CD/0000000002", "Caves/save/shardindex", "Master/save/session/AB/0000000002", "Master/save/shardindex"].map(|f| format!("DoNotStarveTogether/config/server/{f}"))
        );
        assert_eq!(laid(Starve, &["Master/save/saveindex", "Master/save/session/AB/1"]).unwrap().len(), 2);
        assert!(laid(Starve, &["Master/save/shardindex"]).unwrap_err().contains("no saved day"));
        assert!(laid(Starve, &["Cluster_1/cluster.ini", "OldMaster/save/shardindex"]).unwrap_err().contains("Cluster folder"));
        assert!(laid(Starve, &["a/Master/save/shardindex", "b/Master/save/shardindex"]).unwrap_err().contains("more than one"));

        let keeper = |names: &[&str]| laid_as(Keeper, &["2"], &["a b/worlds/2.world.gzip", "a b/worlds/0.world.gzip"], names);
        assert_eq!(keeper(&["worlds/0.world.gzip", "worlds/0.world.gzip.bak"]).unwrap(), ["a b/worlds/2.world.gzip"]);
        assert_eq!(keeper(&["0.world.gzip", "2.world.gzip"]).unwrap(), ["a b/worlds/2.world.gzip"]);
        assert!(keeper(&["0.world.gzip", "1.world.gzip"]).unwrap_err().contains("more than one"));
        assert!(keeper(&["saves/0.json"]).unwrap_err().contains("no Core Keeper world"));
        assert!(laid_as(Keeper, &["1"], &["w/0.world.gzip"], &["0.world.gzip"]).unwrap_err().contains("back it up"));

        let vintage = |own: &[&str], names: &[&str]| laid_as(Vintage, &[], own, names);
        let saves = ["data/BackupSaves/default-1.vcdbs", "data/Saves/default.vcdbs"];
        assert_eq!(vintage(&saves, &["Saves/my land.vcdbs", "Saves/my land.vcdbs-wal", "BackupSaves/old.vcdbs"]).unwrap(), ["data/Saves/default.vcdbs", "data/Saves/default.vcdbs-wal"]);
        assert_eq!(vintage(&["data/Saves/a.vcdbs"], &["b.vcdbs"]).unwrap(), ["data/Saves/a.vcdbs"]);
        assert!(vintage(&["data/Saves/a.vcdbs", "data/Saves/b.vcdbs"], &["b.vcdbs"]).unwrap_err().contains("which it plays"));
        assert!(vintage(&["data/serverconfig.json"], &["b.vcdbs"]).unwrap_err().contains("back it up"));
        assert!(vintage(&saves, &["a.vcdbs", "b.vcdbs"]).unwrap_err().contains("more than one"));

        let rising = |own: &[&str], names: &[&str]| laid_as(Rising, &[], own, names);
        let saves = |v: &str, f: &str| format!("save-data/Saves/{v}/world1/{f}");
        let (old, own) = (saves("v3", "AutoSave_900.save"), saves("v4", "AutoSave_41.save.gz"));
        let theirs = ["v4/abc/AutoSave_9.save.gz", "v4/abc/AutoSave_10.save.gz", "v4/abc/SessionId.json", "v4/abc/ServerHostSettings.json"];
        assert_eq!(rising(&[&old, &own], &theirs).unwrap(), [saves("v4", "AutoSave_5000000.save.gz"), saves("v4", "SessionId.json")]);
        // which of theirs: the last by number, not by name
        let z = repack(Rising, &Plays { own: vec![own.clone()], ..Plays::default() }, zip_with(&[("AutoSave_9.save.gz", "old"), ("AutoSave_10.save.gz", "new")]), std::io::Cursor::new(Vec::new())).unwrap();
        let mut z = zip::ZipArchive::new(z).unwrap();
        let mut got = String::new();
        std::io::Read::read_to_string(&mut z.by_index(0).unwrap(), &mut got).unwrap();
        assert_eq!((z.len(), got.as_str()), (1, "new"));
        // a clock that is behind: still after the server's own
        assert_eq!(rising(&[&saves("v4", "AutoSave_6000000.save.gz")], &["AutoSave_1.save"]).unwrap(), [saves("v4", "AutoSave_6100000.save")]);
        assert!(rising(&[&own], &["Saves/v3/w/AutoSave_1.save"]).unwrap_err().contains("another version"));
        assert!(rising(&[&own, "save-data/Saves/v4/world2/AutoSave_1.save.gz"], &theirs).unwrap_err().contains("which it plays"));
        assert!(rising(&["save-data/Settings/ServerHostSettings.json"], &theirs).unwrap_err().contains("back it up"));
        assert!(rising(&[&own], &["a/AutoSave_1.save", "b/AutoSave_1.save"]).unwrap_err().contains("more than one"));
        assert!(rising(&[&own], &["AutoSave_x.save", "photo.png"]).unwrap_err().contains("no V Rising world"));

        let at = |f: &str| format!("serverconfig/Saves/DedicatedServer/Multiplayer/0000000001/{f}");
        let sons = |names: &[&str]| laid_as(Sons, &["0000000001"], &[&at("SaveData.zip"), "serverconfig/Saves/DedicatedServer/Multiplayer/0000000002/SaveData.zip"], names);
        assert_eq!(sons(&["Multiplayer/1430/SaveData.zip", "Multiplayer/1430/SaveDataThumbnail.png", "MultiplayerClient/77/SaveData.zip"]).unwrap(), [at("SaveData.zip"), at("SaveDataThumbnail.png")]);
        assert!(sons(&["Saves/SinglePlayer/14/SaveData.zip"]).unwrap_err().contains("played alone"));
        assert!(sons(&["MultiplayerClient/77/SaveData.zip"]).unwrap_err().contains("no Sons of the Forest world"));
        assert!(laid_as(Sons, &["0000000003"], &[&at("SaveData.zip")], &["1/SaveData.zip"]).unwrap_err().contains("back it up"));
        assert!(repack(Palworld, &Plays::default(), zip_of(&["Level.sav"]), std::io::Cursor::new(Vec::new())).unwrap_err().contains("back it up"));
    }

    // a save that is itself the zip goes over as it is, and what is laid out
    // is in the folders the server's backups hold
    #[test]
    fn a_world_goes_where_the_catalogue_keeps_it() {
        let save = zip_of(&["old/level.dat0"]);
        let whole = save.get_ref().clone();
        let out = repack(Uploads::Factorio, &Plays { set: vec!["Base".into()], ..Plays::default() }, save, std::io::Cursor::new(Vec::new())).unwrap();
        let mut z = zip::ZipArchive::new(out).unwrap();
        let mut got = Vec::new();
        std::io::Read::read_to_end(&mut z.by_index(0).unwrap(), &mut got).unwrap();
        assert_eq!(got, whole);
        let picked: &[(&str, &[&str])] = &[
            ("minecraft-bedrock", &["level.dat", "db/CURRENT"]), ("factorio", &["a/level.dat0"]), ("ark-survival-evolved", &["Midgard.ark"]), ("ark-survival-ascended", &["Midgard.ark"]),
            ("enshrouded", &["3ad85aea"]), ("rust", &["proceduralmap.4000.77.1.sav"]), ("rust-staging", &["proceduralmap.4000.77.1.sav"]), ("palworld", &["Level.sav"]),
            ("7-days-to-die", &["Navezgane/a/main.ttw"]), ("valheim", &["Midgard.db", "Midgard.fwl"]), ("terraria", &["Midgard.wld"]), ("minecraft", &["level.dat"]),
        ];
        let games = catalogue();
        for (id, names) in picked {
            let kind = Uploads::of(id).unwrap();
            let game = games.game(id).unwrap();
            for n in laid(kind, names).unwrap() {
                assert!(game.world.iter().any(|w| n.strip_prefix(w.as_str()).is_some_and(|r| r.starts_with('/'))), "{id}: {n}");
            }
            for var in kind.settings() {
                assert!(game.settings.iter().any(|s| s.var == *var), "{id} has no {var}");
            }
        }
    }

    // where the start line says these games keep their worlds,
    // and the settings that name it
    #[test]
    fn a_world_goes_where_the_start_line_says() {
        let games = catalogue();
        for (id, says) in [
            ("don-t-starve-together", "-persistent_storage_root /home/container/DoNotStarveTogether -conf_dir config -cluster server "),
            ("core-keeper", "-world {{WORLD_INDEX}} "),
            ("vintage-story", "--dataPath ./data "),
            ("v-rising", "-persistentDataPath save-data"),
            ("v-rising-bepinex", "-persistentDataPath save-data "),
            ("sons-of-the-forest", "-dedicatedserver.SaveSlot \"{{SAVE_SLOT}}\""),
        ] {
            let game = games.game(id).unwrap();
            assert!(game.recipe.startup.contains(says), "{id}: {}", game.recipe.startup);
            // the folders named hold what is laid out
            let named: &[&str] = match id {
                "v-rising" | "v-rising-bepinex" => &["save-data/Saves"],
                _ => &[],
            };
            assert_eq!(game.world, named, "{id}");
            for var in Uploads::of(id).unwrap().settings() {
                assert!(game.settings.iter().any(|s| s.var == *var), "{id} has no {var}");
            }
        }
    }

    fn unpacked(z: std::io::Cursor<Vec<u8>>) -> BTreeMap<String, String> {
        let mut z = zip::ZipArchive::new(z).unwrap();
        (0..z.len()).map(|i| {
            let mut e = z.by_index(i).unwrap();
            let mut s = String::new();
            e.read_to_string(&mut s).unwrap();
            (e.name().unwrap().to_string(), s)
        }).collect()
    }

    // what a person has on their own computer, each file holding its own path
    fn on_disk(files: &[&str]) -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        for f in files {
            let p = tmp.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, f).unwrap();
        }
        tmp
    }

    fn from_disk(kind: Uploads, plays: &Plays, dir: &Path, picks: &[&str]) -> Result<BTreeMap<String, String>, String> {
        let paths: Vec<PathBuf> = picks.iter().map(|p| dir.join(p)).collect();
        let (from, names) = picked(kind, &paths)?;
        from.laid(UPLOAD_MOST, kind, plays, &names, std::io::Cursor::new(Vec::new())).map(unpacked).map_err(in_files)
    }

    fn plays(set: &[&str], own: &[&str]) -> Plays {
        Plays { set: set.iter().map(|s| s.to_string()).collect(), own: own.iter().map(|s| s.to_string()).collect(), ..Plays::default() }
    }

    // a folder, some of its files or one of them: the same world comes of it
    #[test]
    fn a_world_comes_from_its_folder_or_its_files() {
        let mc = on_disk(&["saves/Home/level.dat", "saves/Home/region/r.0.0.mca", "saves/Home_nether/level.dat", "saves/Other/level.dat"]);
        for pick in ["saves/Home", "saves/Home/level.dat"] {
            let got = from_disk(Uploads::Java, &Plays::default(), mc.path(), &[pick]).unwrap();
            assert_eq!(got.into_iter().collect::<Vec<_>>(), [("world/level.dat", "saves/Home/level.dat"), ("world/region/r.0.0.mca", "saves/Home/region/r.0.0.mca"), ("world_nether/level.dat", "saves/Home_nether/level.dat")].map(|(a, b)| (a.to_string(), b.to_string())), "{pick}");
        }
        let e = from_disk(Uploads::Java, &Plays::default(), mc.path(), &["saves"]).unwrap_err();
        assert!(e.contains("choose the one you want") && !e.contains("zip"), "{e}");

        let t = on_disk(&["Worlds/My Land.wld", "Worlds/My Land.twld", "Worlds/My Land.wld.bak", "Worlds/My Land 2.wld"]);
        let got = from_disk(Uploads::Modded, &plays(&["Midgard"], &[]), t.path(), &["Worlds/My Land.wld"]).unwrap();
        assert_eq!(got.keys().collect::<Vec<_>>(), ["saves/Worlds/Midgard.twld", "saves/Worlds/Midgard.wld"]);
        assert_eq!(got["saves/Worlds/Midgard.wld"], "Worlds/My Land.wld");
        assert!(from_disk(Uploads::Modded, &plays(&["Midgard"], &[]), t.path(), &["Worlds"]).unwrap_err().contains("more than one"));

        // the map is known by the folder the world's lies in
        let own = ".local/share/7DaysToDie/Saves/Navezgane/My Game/main.ttw";
        let d = on_disk(&["Saves/Navezgane/Ours/main.ttw", "Saves/Pregen06k/Ours/main.ttw"]);
        assert_eq!(from_disk(Uploads::SevenDays, &plays(&[], &[own]), d.path(), &["Saves/Navezgane/Ours"]).unwrap()[own], "Saves/Navezgane/Ours/main.ttw");
        assert!(from_disk(Uploads::SevenDays, &plays(&[], &[own]), d.path(), &["Saves/Pregen06k/Ours"]).unwrap_err().contains("on the map Pregen06k"));

        let f = on_disk(&["old/level.dat0"]);
        assert!(from_disk(Uploads::Factorio, &plays(&["Base"], &[]), f.path(), &["old"]).unwrap_err().contains(".zip"));
    }

    // since 1.0 a world is a folder by its name, and before two files
    #[test]
    fn a_valheim_world_of_either_kind_goes_on() {
        let at = |n: &str| format!(".config/unity3d/IronGate/Valheim/worlds_local/{n}");
        let v = |names: &[&str]| laid(Uploads::Valheim, names);
        let new = ["w/Midgard/_main.3.fwl2", "w/Midgard/_main.3.db2", "w/Midgard/00_01__3_1.chunk"];
        assert_eq!(v(&new).unwrap(), ["Midgard/00_01__3_1.chunk", "Midgard/_main.3.db2", "Midgard/_main.3.fwl2"].map(at));
        // zipped without its folder: nothing says it is another world
        assert_eq!(v(&["_main.3.fwl2", "_main.3.db2"]).unwrap(), ["Midgard/_main.3.db2", "Midgard/_main.3.fwl2"].map(at));
        assert!(v(&["Asgard/_main.3.fwl2", "Asgard/_main.3.db2"]).unwrap_err().contains("called Asgard"));
        assert!(v(&["photo.png"]).unwrap_err().contains(".fwl2"));
        let d = on_disk(&["worlds_local/Midgard/_main.3.fwl2", "worlds_local/Midgard/_main.3.db2", "worlds_local/Asgard/_main.1.fwl2"]);
        for pick in ["worlds_local", "worlds_local/Midgard", "worlds_local/Midgard/_main.3.fwl2"] {
            let got = from_disk(Uploads::Valheim, &plays(&["Midgard"], &[]), d.path(), &[pick]).unwrap();
            assert_eq!(got.into_keys().collect::<Vec<_>>(), ["Midgard/_main.3.db2", "Midgard/_main.3.fwl2"].map(at), "{pick}");
        }
    }

    // a Project Zomboid world goes under the name the server's own has: its
    // settings, accounts and mark stay, the world's rules come along
    #[test]
    fn a_zomboid_world_takes_the_servers_name() {
        let own = [".cache/Saves/Multiplayer/ours/map_meta.bin", ".cache/Saves/Multiplayer/old/map_meta.bin"];
        let keep = [(".cache/Server/.commonty-world", "ours"), (".cache/Server/ours.ini", "settings"), (".cache/Server/ours_SandboxVars.lua", "old rules"), (".cache/db/ours.db", "accounts")];
        let p = Plays { keep: keep.map(|(n, b)| (n.to_string(), b.as_bytes().to_vec())).to_vec(), ..plays(&[], &own) };
        let d = on_disk(&["Zomboid/Saves/Multiplayer/fun/map_meta.bin", "Zomboid/Saves/Multiplayer/fun/map/1.bin", "Zomboid/Server/fun_SandboxVars.lua", "Zomboid/Server/fun.ini", "Zomboid/db/fun.db"]);
        for pick in ["Zomboid", "Zomboid/Saves/Multiplayer/fun", "Zomboid/Saves/Multiplayer/fun/map_meta.bin"] {
            let got = from_disk(Uploads::Zomboid, &p, d.path(), &[pick]).unwrap();
            let want = [
                (".cache/Saves/Multiplayer/ours/map/1.bin", "Zomboid/Saves/Multiplayer/fun/map/1.bin"),
                (".cache/Saves/Multiplayer/ours/map_meta.bin", "Zomboid/Saves/Multiplayer/fun/map_meta.bin"),
                (".cache/Server/.commonty-world", "ours"),
                (".cache/Server/ours.ini", "settings"),
                (".cache/Server/ours_SandboxVars.lua", "Zomboid/Server/fun_SandboxVars.lua"),
                (".cache/db/ours.db", "accounts"),
            ];
            assert_eq!(got.into_iter().collect::<Vec<_>>(), want.map(|(a, b)| (a.to_string(), b.to_string())), "{pick}");
        }
        assert!(laid_as(Uploads::Zomboid, &[], &[], &["fun/map_meta.bin"]).unwrap_err().contains("back it up"));
        assert!(laid_as(Uploads::Zomboid, &[], &own, &["fun/map_meta.bin"]).unwrap_err().contains("which it plays"));
        assert!(laid_as(Uploads::Zomboid, &[], &own[..1], &["readme.txt"]).unwrap_err().contains("no Project Zomboid world"));
    }

    // a whole server as another host packs it: the world in it alone
    #[test]
    fn a_hosts_own_backup_is_read_too() {
        let tmp = tempfile::tempdir().unwrap();
        let pack = |name: &str, files: &[&str]| {
            let gz = flate2::write::GzEncoder::new(std::fs::File::create(tmp.path().join(name)).unwrap(), flate2::Compression::fast());
            let mut t = tar::Builder::new(gz);
            for f in files {
                let mut h = tar::Header::new_gnu();
                h.set_size(f.len() as u64);
                h.set_mode(0o644);
                // as it is, for the name that climbs out
                h.as_gnu_mut().unwrap().name[..f.len()].copy_from_slice(f.as_bytes());
                h.set_cksum();
                t.append(&h, f.as_bytes()).unwrap();
            }
            t.into_inner().unwrap().finish().unwrap();
        };
        pack("backup.tar.gz", &["./server.jar", "./world/level.dat", "./logs/a", "./world/region/r"]);
        let got = from_disk(Uploads::Java, &Plays::default(), tmp.path(), &["backup.tar.gz"]).unwrap();
        assert_eq!(got.into_iter().collect::<Vec<_>>(), [("world/level.dat", "./world/level.dat"), ("world/region/r", "./world/region/r")].map(|(a, b)| (a.to_string(), b.to_string())));
        pack("bad.tar.gz", &["world/level.dat", "../a"]);
        assert!(from_disk(Uploads::Java, &Plays::default(), tmp.path(), &["bad.tar.gz"]).is_err());
        std::fs::write(tmp.path().join("no.tgz"), "not packed").unwrap();
        assert!(from_disk(Uploads::Java, &Plays::default(), tmp.path(), &["no.tgz"]).is_err());
    }

    // a hostile zip writes nothing outside, and only games laid out for sure
    // take one
    #[test]
    fn an_uploaded_zip_that_climbs_out_is_refused() {
        for bad in ["../a", "world/../../a", "/etc/passwd"] {
            assert!(laid(Uploads::Java, &["level.dat", bad]).is_err(), "{bad}");
        }
        for other in ["satisfactory", "rust-autowipe", "terraria-tshock", "cs2"] {
            assert_eq!(Uploads::of(other), None);
        }
        assert!(repack(Uploads::Java, &Plays::default(), std::io::Cursor::new(b"not a zip".to_vec()), std::io::Cursor::new(Vec::new())).is_err());
    }

    // the box's newest backup once, never one taken already, never one
    // too large; a rebuilt VM's saves start again at 1 with a later time
    #[test]
    fn the_newest_backup_is_taken_once() {
        let box_has = json!({ "backups": [{ "save": 3, "at": 100, "bytes": 10 }, { "save": 4, "at": 200, "bytes": 12 }] });
        assert_eq!(to_take(&box_has, &index(&[])), Some((4, 200, 12)));
        assert_eq!(to_take(&box_has, &index(&[(3, 100)])), Some((4, 200, 12)));
        assert_eq!(to_take(&box_has, &index(&[(3, 100), (4, 200)])), None, "taken by another device already");
        let rebuilt = json!({ "backups": [{ "save": 1, "at": 300, "bytes": 9 }] });
        assert_eq!(to_take(&rebuilt, &index(&[(1, 50), (4, 200)])), Some((1, 300, 9)));
        assert_eq!(to_take(&json!({ "backups": [{ "save": 5, "at": 9, "bytes": HANDED_MOST + 1 }] }), &index(&[])), None);
        assert_eq!(too_large(&json!({ "backups": [{ "save": 5, "at": 9, "bytes": HANDED_MOST + 1 }, { "save": 4, "at": 8, "bytes": 1 }] })), Some(HANDED_MOST + 1));
        assert_eq!(too_large(&json!({ "backups": [{ "save": 4, "at": 8, "bytes": HANDED_MOST + 1 }, { "save": 5, "at": 9, "bytes": HANDED_MOST }] })), None, "the newest fits");
        assert_eq!(too_large(&Value::Null), None);
        assert_eq!(to_take(&json!({ "backups": [] }), &index(&[])), None);
        assert_eq!(to_take(&json!({ "error": "x" }), &index(&[])), None);
        // an asleep server's: the copy its box took out
        assert_eq!(to_take(&json!({ "backups": [{ "save": 7, "at": 400, "bytes": 3, "files": 2, "copy": true }] }), &index(&[(4, 200)])), Some((7, 400, 3)));
    }

    // a small zip that unpacks past the most a server takes stops there
    #[test]
    fn a_zip_bomb_is_refused_as_it_unpacks() {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let packed = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        z.start_file("level.dat", packed).unwrap();
        z.write_all(&vec![0u8; 1 << 20]).unwrap();
        let bomb = z.finish().unwrap().into_inner();
        assert!(bomb.len() < 1 << 14, "{}", bomb.len());
        let laid = |most| repack_within(most, Uploads::Java, &Plays::default(), std::io::Cursor::new(bomb.clone()), std::io::Cursor::new(Vec::new()));
        assert!(laid((1 << 20) - 1).unwrap_err().contains("larger than"));
        assert!(laid(1 << 20).is_ok());
    }

    // a box that stops answering while the world goes over, or during the
    // roll back: it is told why, and a roll back is asked only of a whole one
    #[test]
    fn a_box_gone_in_the_middle_is_never_rolled_to_half_a_world() {
        let id = "00000000000000a1";
        for (lost, asked) in [("backup-put", vec!["status", "backup-put"]), ("rollback", vec!["status", "backup-put", "rollback"])] {
        let store = Store { gone: Some(lost), ..Store::default() };
        let version = store.put(&world_path(id), b"a world");
        let k = Known {
            id: id.into(), name: "Ours".into(), game: "terraria".into(), owner: None, node: "n".into(),
            carrier: Some([1; 32]), place: Place::Owner, thing: "terraria".into(), entry: None,
        };
        let e = Games::default().rolled(&store, &k, Ok((id.into(), version))).unwrap_err();
        assert_eq!(e, "no answer from the box");
        assert_eq!(*store.asked.lock().unwrap(), asked, "{lost}");
        }
    }

    // more files than a server takes: refused before any is read
    #[test]
    fn a_zip_of_too_many_files_is_refused() {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for i in 0..=UPLOAD_FILES {
            z.start_file(format!("{i}"), zip::write::SimpleFileOptions::default()).unwrap();
        }
        let many = z.finish().unwrap().into_inner();
        let out = repack(Uploads::Java, &Plays::default(), std::io::Cursor::new(many), std::io::Cursor::new(Vec::new()));
        assert_eq!(out.unwrap_err(), "that zip holds too many files");
    }

    // storage with every version of every file, and one box with a backup
    #[derive(Default)]
    struct Store {
        files: std::sync::Mutex<BTreeMap<String, Vec<Vec<u8>>>>,
        dir: PathBuf,
        /// the box is up, and stops answering at this ask
        gone: Option<&'static str>,
        asked: std::sync::Mutex<Vec<String>>,
        /// the box's backup is without its mods' files
        light: bool,
    }

    impl Store {
        fn put(&self, path: &str, bytes: &[u8]) -> String {
            let mut files = self.files.lock().unwrap();
            let list = files.entry(path.into()).or_default();
            list.push(bytes.to_vec());
            format!("1:{}", list.len())
        }
    }

    impl Source for Store {
        fn me(&self) -> Result<(String, [u8; 32]), String> {
            Err("no".into())
        }
        fn controller(&self, _: &str, _: &Value) -> Result<Value, String> {
            Err("no".into())
        }
        fn ask(&self, _: &[u8; 32], ask: &Value, _: Duration) -> Result<Value, String> {
            if let Some(lost) = self.gone {
                let what = ask["box"]["do"].as_str().or(ask["req"]["do"].as_str()).unwrap_or_default();
                self.asked.lock().unwrap().push(what.to_string());
                return match what {
                    "status" => Ok(json!({ "vm": true, "spec": true })),
                    what if what == lost => Err("no answer from the box".into()),
                    _ => Ok(json!({ "save": 12 })),
                };
            }
            Ok(match ask["box"]["do"].as_str() {
                Some("backups") => json!({ "backups": [{ "save": 9, "at": 900, "bytes": 3, "without_mods": self.light }] }),
                _ => json!({ "bytes_b64": "bmV3", "offset": 0, "total": 3, "end": true }),
            })
        }
        fn invited(&self) -> Vec<crate::games::Invited> {
            vec![]
        }
        fn players_of(&self, _: &str) -> Vec<(String, String, bool)> {
            vec![]
        }
        fn names(&self) -> BTreeMap<String, String> {
            BTreeMap::new()
        }
        fn members(&self) -> BTreeMap<String, String> {
            BTreeMap::new()
        }
        fn invites(&self, _: &str) -> Option<Value> {
            None
        }
        fn change_invites(&self, _: &str, _: [u8; 32], _: commonty_app_device::invites::Stand) -> Result<(), String> {
            Err("no".into())
        }
        fn poke(&self, _: &str, _: u16) -> Result<(), String> {
            Err("no".into())
        }
        fn ssh_key(&self) -> Result<String, String> {
            Err("no".into())
        }
        fn mods_get(&self, _: &str) -> Result<Vec<u8>, String> {
            Err("no".into())
        }
        fn kept(&self) -> Result<Option<Vec<u8>>, String> {
            Ok(None)
        }
        fn keep(&self, _: &[u8]) {}
        fn here(&self) -> Option<u64> {
            Some(1)
        }
        fn store_read(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
            Ok(self.files.lock().unwrap().get(path).and_then(|l| l.last().cloned()))
        }
        fn store_write(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
            self.put(path, bytes);
            Ok(())
        }
        fn store_put(&self, path: &str, file: &Path) -> Result<String, String> {
            Ok(self.put(path, &std::fs::read(file).map_err(|e| e.to_string())?))
        }
        fn store_versions(&self, path: &str) -> Result<Vec<String>, String> {
            let n = self.files.lock().unwrap().get(path).map_or(0, Vec::len);
            Ok((1..=n).rev().map(|i| format!("1:{i}")).collect())
        }
        fn store_history(&self, path: &str) -> Result<Vec<(String, u64, u64)>, String> {
            let files = self.files.lock().unwrap();
            let list = files.get(path).map(Vec::as_slice).unwrap_or_default();
            Ok(list.iter().enumerate().rev().map(|(i, b)| (format!("1:{}", i + 1), 10 * (i as u64 + 1), b.len() as u64)).collect())
        }
        fn store_piece(&self, path: &str, _: &str, _: u64, _: usize) -> Result<(Vec<u8>, u64), String> {
            let b = self.files.lock().unwrap().get(path).and_then(|l| l.last().cloned()).ok_or("no")?;
            let total = b.len() as u64;
            Ok((b, total))
        }
        fn store_list(&self, prefix: &str) -> Vec<String> {
            self.files.lock().unwrap().keys().filter(|k| k.starts_with(prefix)).cloned().collect()
        }
        fn scratch(&self) -> Result<PathBuf, String> {
            Ok(self.dir.clone())
        }
        fn now(&self) -> u64 {
            1000
        }
        fn later(&self, f: Box<dyn FnOnce() + Send>) {
            f()
        }
        fn sleep(&self, _: Duration) {}
    }

    #[test]
    fn a_world_kept_without_its_mods_says_so() {
        // a list of before does not say, and none is said of it
        let i: Index = serde_json::from_value(json!({ "name": "a", "game": "g", "worlds": [{ "version": "1:1", "save": 1, "at": 1, "bytes": 5 }, { "version": "1:2", "save": 2, "at": 2, "bytes": 5, "without_mods": true }] })).unwrap();
        let live = ["1:1".to_string(), "1:2".to_string()];
        let said: Vec<Value> = shown(&i, &live, "a").iter().map(|w| w["without_mods"].clone()).collect();
        assert_eq!(said, [true, false]);
        // taken from the box, it is noted
        let dir = tempfile::tempdir().unwrap();
        let store = Store { dir: dir.path().into(), light: true, ..Store::default() };
        let k = Known {
            id: "00000000000000a1".into(), name: "Ours".into(), game: "terraria".into(), owner: None, node: "n".into(),
            carrier: Some([1; 32]), place: Place::Owner, thing: "terraria".into(), entry: None,
        };
        Games::default().take(&store, &k).unwrap();
        assert!(read_index(&store, &k.id).unwrap().unwrap().worlds[0].without_mods);
    }

    #[test]
    fn an_empty_backup_of_before_is_not_offered() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store { dir: dir.path().into(), ..Store::default() };
        let id = "00000000000000a1";
        let empty = zip::ZipWriter::new(std::io::Cursor::new(Vec::new())).finish().unwrap().into_inner();
        assert_eq!(empty.len() as u64, EMPTY_ZIP);
        store.put(&world_path(id), &empty);
        store.put(&world_path(id), b"a world");
        store.put(&world_path(id), b"size not known");
        let at = |n: u64, bytes: u64| json!({ "version": format!("1:{n}"), "save": n, "at": n, "bytes": bytes });
        store.put(&index_path(id), json!({ "name": "Ours", "game": "project-zomboid", "worlds": [at(1, EMPTY_ZIP), at(2, 7), at(3, 0)] }).to_string().as_bytes());
        let i = read_index(&store, id).unwrap().unwrap();
        let live = store.store_versions(&world_path(id)).unwrap();
        let shown: Vec<Value> = shown(&i, &live, id).iter().map(|w| w["version"].clone()).collect();
        assert_eq!(shown, ["1:3", "1:2"]);
    }

    // a list that does not read is not an empty one: it is kept aside as it
    // was, and the list is made again from the versions storage holds
    #[test]
    fn an_unreadable_world_list_is_kept_and_built_again() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store { dir: dir.path().into(), ..Store::default() };
        let id = "00000000000000a1";
        for world in [b"one", b"two"] {
            store.put(&world_path(id), world);
        }
        let odd = br#"{"name":"Ours","game":"terraria","worlds":17}"#;
        store.put(&index_path(id), odd);
        let games = Games::default();
        let listed = || read_index(&store, id).unwrap().unwrap().worlds.last().map(|w| w.version.clone());
        assert_eq!(listed().as_deref(), Some("1:2"), "what storage has is listed");
        assert_eq!(store.store_read(&index_path(id)).unwrap().unwrap(), odd, "looking writes nothing");

        let k = Known {
            id: id.into(), name: "Ours".into(), game: "terraria".into(), owner: None, node: "n".into(),
            carrier: Some([1; 32]), place: Place::Owner, thing: "terraria".into(), entry: None,
        };
        games.take(&store, &k).unwrap();
        let aside: Vec<String> = store.store_list(FOLDER).into_iter().filter(|n| n.contains("unread")).collect();
        assert_eq!(aside.len(), 1, "{aside:?}");
        assert_eq!(store.store_read(&aside[0]).unwrap().unwrap(), odd);
        let now: Index = serde_json::from_slice(&store.store_read(&index_path(id)).unwrap().unwrap()).unwrap();
        let versions: Vec<&str> = now.worlds.iter().map(|w| w.version.as_str()).collect();
        assert_eq!(versions, ["1:1", "1:2", "1:3"]);
        assert_eq!((now.name.as_str(), now.game.as_str()), ("Ours", "terraria"));
    }

    #[test]
    fn worlds_stay_out_of_files() {
        assert!(world_path("00000000000000a1").starts_with(commonty_app_core::apps::FOLDER));
        assert!(index_path("00000000000000a1").starts_with(commonty_app_core::apps::FOLDER));
    }
}
