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
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

pub const FOLDER: &str = ".commonty/games/";
/// a backup's piece, either way (the runner's)
pub const PIECE: u64 = 4 << 20;
/// a backup taken out, at most
pub const TAKE_MOST: u64 = 16 << 30;
/// servers one pass looks at, at most
const PASS_MOST: usize = 8;
/// a pass every this long while the app runs
pub const PASS_EVERY: u64 = 300;
/// versions an index names, at most
const INDEX_MOST: usize = 2000;
const PIECE_WAIT: Duration = Duration::from_secs(200);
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
}

/// The box's backup to take: its newest, unless that one was taken already
/// (by this device or another of the owner's) or is too large
pub fn to_take(backups: &Value, index: &Index) -> Option<(u64, u64, u64)> {
    let newest = backups["backups"].as_array()?.iter()
        .filter_map(|b| Some((b["save"].as_u64()?, b["at"].as_u64().unwrap_or(0), b["bytes"].as_u64().unwrap_or(0))))
        .max_by_key(|(save, at, _)| (*at, *save))?;
    let taken = index.worlds.iter().any(|w| w.save == newest.0 && w.at == newest.1);
    (!taken && newest.2 <= TAKE_MOST).then_some(newest)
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

fn read_index(src: &dyn Source, id: &str) -> Result<Option<Index>, String> {
    Ok(src.store_read(&index_path(id))?.and_then(|b| serde_json::from_slice(&b).ok()))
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
        let carrier = k.carrier.ok_or("its box is not known yet")?;
        let list = src.ask(&carrier, &box_ask(&k.node, json!({ "do": "backups" })), LOOK_WAIT)?;
        let mut index = read_index(src, &k.id)?.unwrap_or_default();
        let Some((save, at, _)) = to_take(&list, &index) else { return Ok(()) };
        // a file of this pass alone, gone with it whatever becomes of it
        let part = Part::new(&src.scratch()?, &k.id)?;
        let mut f = std::fs::File::create(&part.0).map_err(|e| e.to_string())?;
        let mut offset = 0u64;
        loop {
            let p = src.ask(&carrier, &box_ask(&k.node, json!({ "do": "backup-get", "save": save, "offset": offset })), PIECE_WAIT)?;
            let bytes = base64::engine::general_purpose::STANDARD.decode(p["bytes_b64"].as_str().unwrap_or_default()).map_err(|_| "an odd piece of the backup")?;
            let total = p["total"].as_u64().unwrap_or(0);
            if p["offset"].as_u64() != Some(offset) || bytes.len() as u64 > PIECE || total > TAKE_MOST || offset + bytes.len() as u64 > total {
                return Err("an odd piece of the backup".into());
            }
            f.write_all(&bytes).map_err(|e| e.to_string())?;
            offset += bytes.len() as u64;
            if p["end"] == true {
                break;
            }
            if bytes.is_empty() {
                return Err("the backup ended early".into());
            }
        }
        f.sync_all().map_err(|e| e.to_string())?;
        drop(f);
        let version = src.store_put(&world_path(&k.id), &part.0)?;
        drop(part);
        index.name = k.name.clone();
        index.game = k.game.clone();
        index.worlds.push(World { version, save, at, bytes: offset });
        let extra = index.worlds.len().saturating_sub(INDEX_MOST);
        index.worlds.drain(..extra);
        src.store_write(&index_path(&k.id), &serde_json::to_vec(&index).map_err(|e| e.to_string())?)
    }

    /// The Worlds section: the backups kept in storage, newest first, those
    /// the box holds, and kept worlds of the game from servers deleted since
    pub fn worlds_of(&self, src: &dyn Source, id: &str) -> Result<Value, String> {
        let k = self.known(src, id)?;
        let shown = |i: &Index, live: &[String], from: &str| -> Vec<Value> {
            let mut w: Vec<&World> = i.worlds.iter().filter(|w| live.contains(&w.version)).collect();
            w.sort_by_key(|w| std::cmp::Reverse((w.at, w.save)));
            w.iter().map(|w| json!({ "version": w.version, "at": w.at, "bytes": w.bytes, "from": from })).collect()
        };
        let kept = match read_index(src, id)? {
            Some(i) => shown(&i, &src.store_versions(&world_path(id))?, id),
            None => vec![],
        };
        let mine: Vec<String> = self.owned(src);
        let mut others = vec![];
        for name in src.store_list(FOLDER) {
            let Some(other) = name.strip_prefix(FOLDER).and_then(|r| r.strip_suffix("/worlds.json")) else { continue };
            if other == id || mine.iter().any(|m| m == other) {
                continue;
            }
            let Some(i) = read_index(src, other)? else { continue };
            if i.game != k.game {
                continue;
            }
            let w = shown(&i, &src.store_versions(&world_path(other))?, other);
            if !w.is_empty() {
                others.push(json!({ "id": other, "name": i.name, "worlds": w.into_iter().take(10).collect::<Vec<_>>() }));
            }
        }
        Ok(json!({ "kept": kept, "others": others }))
    }

    /// Back up now: the game saves and its box keeps the backup, then it is
    /// taken into storage behind the screen
    pub fn backup_now(&'static self, src: &Arc<dyn Source>, id: &str) -> Result<Value, String> {
        let k = self.known(&**src, id)?;
        let carrier = k.carrier.ok_or("its box is not known yet")?;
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

    fn rolled(&self, src: &dyn Source, k: &Known, what: Result<(String, String), u64>) -> Result<(), String> {
        let carrier = k.carrier.ok_or("its box is not known yet")?;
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
                let path = world_path(&from);
                let mut offset = 0u64;
                loop {
                    let (bytes, total) = src.store_piece(&path, &version, offset, PIECE as usize)?;
                    let end = offset + bytes.len() as u64 >= total;
                    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                    let r = src.ask(&carrier, &box_ask(&k.node, json!({ "do": "backup-put", "offset": offset, "bytes_b64": b64, "end": end })), PIECE_WAIT)?;
                    offset += bytes.len() as u64;
                    if end {
                        break r["save"].as_u64().ok_or("the box kept no backup")?;
                    }
                    if bytes.is_empty() {
                        return Err("the world ended early".into());
                    }
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn index(worlds: &[(u64, u64)]) -> Index {
        Index { worlds: worlds.iter().map(|(save, at)| World { version: format!("1:{save}"), save: *save, at: *at, bytes: 1 }).collect(), ..Index::default() }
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
        assert_eq!(to_take(&json!({ "backups": [{ "save": 5, "at": 9, "bytes": TAKE_MOST + 1 }] }), &index(&[])), None);
        assert_eq!(to_take(&json!({ "backups": [] }), &index(&[])), None);
        assert_eq!(to_take(&json!({ "error": "x" }), &index(&[])), None);
        // an asleep server's: the copy its box took out
        assert_eq!(to_take(&json!({ "backups": [{ "save": 7, "at": 400, "bytes": 3, "files": 2, "copy": true }] }), &index(&[(4, 200)])), Some((7, 400, 3)));
    }

    #[test]
    fn worlds_stay_out_of_files() {
        assert!(world_path("00000000000000a1").starts_with(commonty_app_core::apps::FOLDER));
        assert!(index_path("00000000000000a1").starts_with(commonty_app_core::apps::FOLDER));
    }
}
