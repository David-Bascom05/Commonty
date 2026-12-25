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
use crate::games::{Games, Known, Move, Source};
use commonty_games_core::catalogue::bundled as catalogue;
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
/// how long a move waits for the game to be installed and running
const INSTALLED_WITHIN: u64 = 1800;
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

/// A move not finished, beside the server's worlds, so no device of the
/// owner's takes the new box's empty world meanwhile and any can finish it.
/// Its own file: a backup taken meanwhile writes only the index
pub fn move_path(id: &str) -> String {
    format!("{FOLDER}{id}/moving.json")
}

/// The note, `null` once done; one that does not read is an error, never
/// taken as none
pub(crate) fn read_move(src: &dyn Source, id: &str) -> Result<Option<Move>, String> {
    match src.store_read(&move_path(id))? {
        None => Ok(None),
        Some(b) => serde_json::from_slice(&b).map_err(|e| format!("the note of its move does not read: {e}")),
    }
}

/// a move asked this lately may still be on its way to the controller
const ASKED_WITHIN: u64 = 600;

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

/// The box's `settings` answer as the ask that configures another box: its
/// values, and its auto-stop, backup interval and update on start
pub fn asked_again(game: &str, shown: &Value) -> Value {
    json!({
        "game": { "catalogue": game },
        "settings": if shown["settings"].is_object() { shown["settings"].clone() } else { json!({}) },
        "update_on_start": shown["update_on_start"] == true,
        "auto_stop": shown["auto_stop"]["enabled"].as_bool(),
        "auto_stop_after_secs": shown["auto_stop"]["after_secs"].as_u64(),
        "backup_every_secs": shown["backup_every_secs"].as_u64(),
    })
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
fn read_index(src: &dyn Source, id: &str) -> Result<Option<Index>, String> {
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
        add_world(&mut index, World { version, save: 0, at, bytes });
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
            self.save(&**src);
        }
        // a move the app did not finish (it was closed) is finished first
        let mut moving = self.moving(&**src);
        for id in self.owned(&**src).into_iter().take(PASS_MOST) {
            if !moving.contains(&id) && !matches!(read_move(&**src, &id), Ok(None)) {
                moving.push(id);
            }
        }
        for id in &moving {
            if self.roll_start(&**src, id) {
                let r = self.finish_move(&**src, id);
                self.roll_end(&**src, id, r.err());
            }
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
            // a moving server's new box holds no world of its own yet
            if moving.contains(&id) || self.move_of(&**src, &id).is_some() {
                continue;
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
        // while a move's world is not yet put, the box's is not the server's
        if read_move(src, &k.id)?.is_some_and(|m| !self.move_put(src, &k.id, m.at)) {
            return Ok(());
        }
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
        add_world(&mut index, World { version, save, at, bytes: offset });
        write_index(src, &k.id, &index)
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

    /// A server just stopped: once its box has copied the stop's world, it
    /// is taken into storage, so it is safe there before the next pass
    pub(crate) fn take_after_stop(&'static self, src: &Arc<dyn Source>, id: &str) {
        let (s, id) = (src.clone(), id.to_string());
        src.later(Box::new(move || {
            let since = s.now();
            while s.now() <= since + UP_WITHIN {
                s.sleep(Duration::from_secs(5));
                let Ok(k) = self.known(&*s, &id) else { return };
                let Some(carrier) = k.carrier else { return };
                let down = s.ask(&carrier, &node_ask(&k.node, json!({ "do": "status" })), LOOK_WAIT).is_ok_and(|v| v["vm"] == false && v["busy"] != true);
                if down {
                    return self.worlds_pass(&s, Some(&id));
                }
            }
        }));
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
            // a world the person picked stands for the one a move would
            // put back, once it is there
            let r = self.rolled(&*s, &k, what).and_then(|()| self.set_move(&*s, &id, None));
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

    /// The newest version of server `id`'s world in storage, and when its
    /// game left it so
    fn newest_kept(&self, src: &dyn Source, id: &str) -> Result<Option<(String, u64)>, String> {
        let Some(index) = read_index(src, id)? else { return Ok(None) };
        let live = src.store_versions(&world_path(id))?;
        Ok(index.worlds.iter().filter(|w| live.contains(&w.version)).max_by_key(|w| (w.at, w.save)).map(|w| (w.version.clone(), w.at)))
    }

    /// What the page asks before a server whose box cannot run it is moved:
    /// why, the age of the world it would start with, and its mods, which
    /// stay on the old box
    pub fn move_offer(&self, src: &dyn Source, id: &str, why: &str) -> Value {
        // the newest the move would take: storage's, or the box's own, which
        // it copies first
        let kept = self.newest_kept(src, id).ok().flatten().map(|(_, at)| at);
        let boxed = self.known(src, id).ok().and_then(|k| {
            let list = src.ask(&k.carrier?, &box_ask(&k.node, json!({ "do": "backups" })), LOOK_WAIT).ok()?;
            list["backups"].as_array()?.iter().filter_map(|b| b["at"].as_u64()).max()
        });
        let at = kept.max(boxed);
        // no copy on the box: play after the newest kept one is not carried
        json!({ "move": true, "why": why, "at": at, "unsure": boxed.is_none(), "mods": self.mods_heard(src, id) })
    }

    /// Move a stopped server to a box with room: its latest world taken into
    /// storage, the server placed again, given its settings and that world.
    /// Behind the screen; the page shows how it goes
    pub fn move_server(&'static self, src: &Arc<dyn Source>, id: &str) -> Result<Value, String> {
        let k = self.known(&**src, id)?;
        if k.entry.is_none() {
            return Err("only the server's owner may".into());
        }
        if !self.roll_start(&**src, id) {
            return Err("a roll back or move of it is under way".into());
        }
        let (s, id) = (src.clone(), id.to_string());
        src.later(Box::new(move || {
            let r = self.moved(&*s, &k).and_then(|()| self.finish_move(&*s, &id));
            self.roll_end(&*s, &id, r.err());
        }));
        Ok(json!({ "moving": true }))
    }

    // up to the controller's move: nothing is changed unless the world to
    // carry is safe in storage
    fn moved(&self, src: &dyn Source, k: &Known) -> Result<(), String> {
        let carrier = k.carrier.ok_or("its box is not known yet")?;
        let from = k.entry.as_ref().and_then(|c| c["boxKey"].as_str()).unwrap_or_default().to_string();
        let pending = read_move(src, &k.id)?.filter(|m| !self.move_put(src, &k.id, m.at));
        if pending.as_ref().is_some_and(|m| m.from == from && src.now() < m.at + ASKED_WITHIN) {
            return Err("a move of it is under way".into());
        }
        // a note of a move from this box that never happened would have the
        // copy below skipped
        if pending.as_ref().is_some_and(|m| m.from == from) {
            if self.fresh_box(src, &k.id)? != from {
                return Err("it has moved already".into());
            }
            self.set_move(src, &k.id, None)?;
        }
        // moved before and its world not yet put there: this box holds none
        // of it, so what was to be put is what moves on
        let carried = pending.clone().filter(|m| m.from != from);
        let (version, settings) = match carried {
            Some(m) => (m.version, m.settings),
            None => {
                let answers = src.ask(&carrier, &box_ask(&k.node, json!({ "do": "backups" })), LOOK_WAIT).is_ok();
                let shown = if answers {
                    self.take(src, k).map_err(|e| format!("its latest world could not be copied, so it stays where it is: {e}"))?;
                    src.ask(&carrier, &box_ask(&k.node, json!({ "do": "settings" })), LOOK_WAIT).unwrap_or(Value::Null)
                } else {
                    self.settings_heard(src, &k.id)
                };
                let version = self.newest_kept(src, &k.id)?.map(|(v, _)| v);
                if !answers && version.is_none() {
                    return Err("no copy of its world has been made yet: it can move once its box is back".into());
                }
                (version, asked_again(&k.game, &shown))
            }
        };
        // a note left of a move never made stays none; one still owed stays
        let before = pending.filter(|m| m.from != from);
        self.set_move(src, &k.id, Some(Move { from: from.clone(), version, settings, at: src.now() }))?;
        match src.controller("game-change", &json!({ "id": k.id, "do": "move" })) {
            // what it answered is the server's box now, asked again or not
            Ok(moved) => self.heard_change(src, &moved),
            // refused, or the answer lost on its way: the list says which
            Err(e) => {
                if self.fresh_box(src, &k.id)? == from {
                    self.set_move(src, &k.id, before)?;
                    return Err(crate::games::plain(e));
                }
            }
        }
        self.refresh_list(src);
        Ok(())
    }

    // the box the controller has it on, asked now; an error when it cannot
    // be asked, so nothing is decided on an old list
    fn fresh_box(&self, src: &dyn Source, id: &str) -> Result<String, String> {
        let list = src.controller("games", &Value::Null).map_err(crate::games::plain)?;
        self.list_heard(src, Ok(list));
        self.save(src);
        let k = self.known(src, id)?;
        Ok(k.entry.as_ref().and_then(|c| c["boxKey"].as_str()).unwrap_or_default().to_string())
    }

    // the new box given the settings, then, once the game runs there, the world
    pub(crate) fn finish_move(&self, src: &dyn Source, id: &str) -> Result<(), String> {
        // storage's word on it: another device may have finished it
        let Some(m) = read_move(src, id)? else {
            return self.set_move(src, id, None);
        };
        // its world is there already, only the note was not cleared
        if self.move_put(src, id, m.at) {
            return self.set_move(src, id, None);
        }
        let mut k = self.known(src, id)?;
        // never onto the box it was to leave
        if k.entry.as_ref().and_then(|c| c["boxKey"].as_str()) == Some(m.from.as_str()) {
            if self.fresh_box(src, id)? == m.from {
                // asked a moment ago: it may still be on its way
                if src.now() < m.at + ASKED_WITHIN {
                    return Ok(());
                }
                return self.set_move(src, id, None);
            }
            k = self.known(src, id)?;
        }
        let carrier = k.carrier.ok_or("its box is not known yet")?;
        let since = src.now();
        while let Err(e) = src.ask(&carrier, &box_ask(&k.node, json!({ "do": "configure", "settings": m.settings })), LOOK_WAIT) {
            if src.now() > since + UP_WITHIN {
                return Err(format!("its new box has not taken it yet: {e}"));
            }
            src.sleep(Duration::from_secs(5));
        }
        if let Some(version) = m.version.clone() {
            // installed and running first, so the install never writes over it
            let since = src.now();
            loop {
                let st = src.ask(&carrier, &node_ask(&k.node, json!({ "do": "status" })), LOOK_WAIT).unwrap_or(Value::Null);
                if st["status"]["status"] == "running" {
                    break;
                }
                if src.now() > since + INSTALLED_WITHIN {
                    return Err("the game has not started on its new box; its world is put there once it has".into());
                }
                src.sleep(Duration::from_secs(5));
            }
            // the waits above are long: another device may have finished or
            // the owner picked a world meanwhile
            if read_move(src, id)?.as_ref() != Some(&m) {
                return Ok(());
            }
            self.rolled(src, &k, Ok((id.to_string(), version)))?;
            self.note_put(src, id, m.at);
        }
        self.set_move(src, id, None)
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
    /// two files named after the world (Valheim)
    Valheim,
    /// one file named after the world (Terraria)
    Terraria,
    /// Terraria's, and the mods' file beside it (tModLoader)
    Modded,
}

impl Uploads {
    pub fn of(game: &str) -> Option<Uploads> {
        match game {
            "minecraft" | "minecraft-modpack" | "minecraft-fabric" | "minecraft-forge" | "minecraft-neoforge" | "minecraft-paper" => Some(Uploads::Java),
            "valheim" | "valheim-bepinex" | "valheim-plus-mod" => Some(Uploads::Valheim),
            // not TShock yet: a box of before its start line's fix would take
            // the zip and play on in its own world
            "terraria" => Some(Uploads::Terraria),
            "terraria-tmodloader" => Some(Uploads::Modded),
            _ => None,
        }
    }

    /// The setting that names the world the server plays
    pub fn name_setting(self) -> Option<&'static str> {
        match self {
            Uploads::Java => None,
            Uploads::Valheim => Some("WORLD"),
            Uploads::Terraria | Uploads::Modded => Some("WORLD_NAME"),
        }
    }

    fn folder(self) -> &'static str {
        match self {
            Uploads::Java => "world",
            Uploads::Valheim => ".config/unity3d/IronGate/Valheim/worlds_local",
            Uploads::Terraria | Uploads::Modded => "saves/Worlds",
        }
    }

    fn files(self) -> &'static [&'static str] {
        match self {
            Uploads::Java => &[],
            Uploads::Valheim => &["db", "fwl"],
            Uploads::Terraria | Uploads::Modded => &["wld"],
        }
    }

    // carried when the zip has them
    fn beside(self) -> &'static [&'static str] {
        if self == Uploads::Modded { &["twld"] } else { &[] }
    }
}

// what the box takes back in (the runner's ARCHIVE_MAX), packed or not
const UPLOAD_MOST: u64 = 2 << 30;
const UPLOAD_FILES: usize = 100_000;

/// A world from another host, laid out as this game's server keeps it: into
/// `out`, the zip its box unpacks. `world` is the name the server plays,
/// where its game goes by one. What is not the world is left behind
pub fn repack<R: std::io::Read + std::io::Seek, W: Write + std::io::Seek>(kind: Uploads, world: &str, picked: R, out: W) -> Result<W, String> {
    repack_within(UPLOAD_MOST, kind, world, picked, out)
}

fn repack_within<R: std::io::Read + std::io::Seek, W: Write + std::io::Seek>(most: u64, kind: Uploads, world: &str, picked: R, out: W) -> Result<W, String> {
    let odd = |e: zip::result::ZipError| format!("that zip does not read: {e}");
    let mut from = zip::ZipArchive::new(picked).map_err(odd)?;
    if from.len() > UPLOAD_FILES {
        return Err("that zip holds too many files".into());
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
            return Err("that zip holds a file outside its own folder".into());
        }
        names.push((i, name));
    }
    let put = match kind {
        Uploads::Java => java_world(&names)?,
        _ => named_world(kind, world, &names)?,
    };
    let mut to = zip::ZipWriter::new(out);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    let mut total = 0u64;
    for (i, name) in put {
        to.start_file(name, opts).map_err(odd)?;
        let e = from.by_index(i).map_err(odd)?;
        total += std::io::copy(&mut std::io::Read::take(e, most - total + 1), &mut to).map_err(|e| format!("that zip does not read: {e}"))?;
        if total > most {
            return Err("that world is larger than 2 GB, the most a server takes".into());
        }
    }
    let mut out = to.finish().map_err(odd)?;
    if out.seek(std::io::SeekFrom::End(0)).map_err(|e| e.to_string())? > most {
        return Err("that world is larger than 2 GB, the most a server takes".into());
    }
    Ok(out)
}

// the one folder with level.dat (vanilla), or it and its _nether and
// _the_end beside it (Paper), as world, world_nether and world_the_end
fn java_world(names: &[(usize, String)]) -> Result<Vec<(usize, String)>, String> {
    let mut dirs: Vec<&str> = names.iter().filter_map(|(_, n)| n.strip_suffix("level.dat").filter(|d| d.is_empty() || d.ends_with('/'))).collect();
    dirs.sort_by_key(|d| d.len());
    let mut worlds: Vec<&str> = Vec::new();
    for d in dirs {
        // a backup inside a world is part of it, not another
        if !worlds.iter().any(|w| d.starts_with(w)) {
            worlds.push(d);
        }
    }
    let dimension = |d: &str| d.ends_with("_nether/") || d.ends_with("_the_end/");
    let mains: Vec<&str> = worlds.iter().copied().filter(|d| !dimension(d)).collect();
    let main = match mains[..] {
        [] => return Err("no Minecraft world in that zip: it holds no level.dat".into()),
        [one] => one,
        _ => return Err("that zip holds more than one world: zip the one you want".into()),
    };
    let base = main.trim_end_matches('/');
    let mut into = vec![(main.to_string(), "world/")];
    if !base.is_empty() {
        into.push((format!("{base}_nether/"), "world_nether/"));
        into.push((format!("{base}_the_end/"), "world_the_end/"));
    }
    Ok(names.iter().filter_map(|(i, n)| into.iter().find_map(|(from, to)| n.strip_prefix(from.as_str()).map(|rest| (*i, format!("{to}{rest}"))))).collect())
}

// the files named after the world the server plays, from the folder that
// holds them all (the one nearest the top)
fn named_world(kind: Uploads, world: &str, names: &[(usize, String)]) -> Result<Vec<(usize, String)>, String> {
    let split = |n: &str| n.rsplit_once('/').map_or((String::new(), n.to_string()), |(d, f)| (format!("{d}/"), f.to_string()));
    let has = |dir: &str, file: &str| names.iter().find(|(_, n)| *n == format!("{dir}{file}"));
    let first = kind.files()[0];
    let mut found: Vec<(String, String)> = names
        .iter()
        .map(|(_, n)| split(n))
        .filter_map(|(dir, file)| file.strip_suffix(&format!(".{first}")).map(|stem| (dir.clone(), stem.to_string())))
        .filter(|(dir, stem)| kind.files().iter().all(|ext| has(dir, &format!("{stem}.{ext}")).is_some()))
        .collect();
    found.sort_by_key(|(dir, _)| dir.len());
    let Some((dir, _)) = found.iter().find(|(_, stem)| stem == world) else {
        let others: Vec<&str> = found.iter().map(|(_, s)| s.as_str()).filter(|s| !s.contains("_backup")).collect();
        return Err(match others.first() {
            Some(other) => format!("that world is called {other}, and this server plays {world}: set its world name to {other} under Settings, then upload it again"),
            None => format!("no world in that zip: it holds no {}", kind.files().iter().map(|e| format!("{world}.{e}")).collect::<Vec<_>>().join(" and ")),
        });
    };
    Ok(kind.files().iter().chain(kind.beside()).filter_map(|ext| has(dir, &format!("{world}.{ext}")).map(|(i, _)| (*i, format!("{}/{world}.{ext}", kind.folder())))).collect())
}

impl Games {
    /// A world from another host, from the zip the person picked: kept in
    /// the server's storage and put on the server as a roll back is (the
    /// world it had stays as a save). It counts among the server's worlds
    /// once it is on
    pub fn upload(&'static self, src: &Arc<dyn Source>, id: &str, picked: &std::path::Path) -> Result<Value, String> {
        let k = self.known(&**src, id)?;
        k.entry.as_ref().ok_or("only the server's owner may")?;
        let games = catalogue();
        let game = games.game(&k.game);
        let kind = Uploads::of(&k.game).ok_or("this game takes no uploaded world")?;
        let world = match kind.name_setting() {
            None => String::new(),
            Some(var) => {
                let heard = self.settings_heard(&**src, id);
                if heard.is_null() {
                    return Err("the server has not said its settings yet: try again in a moment".into());
                }
                let default = game.and_then(|g| g.settings.iter().find(|s| s.var == var)).map(|s| s.default.clone()).unwrap_or_default();
                heard["settings"][var].as_str().filter(|w| !w.is_empty()).map_or(default, str::to_string)
            }
        };
        if !self.roll_start(&**src, id) {
            return Err("a roll back of it is under way".into());
        }
        let kept = (|| {
            let part = src.scratch()?.join(format!("{}.upload.part", k.id));
            let read = std::fs::File::open(picked).map_err(|e| e.to_string())?;
            let made = std::fs::File::create(&part).map_err(|e| e.to_string()).and_then(|out| repack(kind, &world, read, out));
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
                    add_world(&mut index, World { version, save: 0, at: s.now(), bytes });
                    write_index(&*s, &id, &index)
                });
            self.roll_end(&*s, &id, r.err());
        }));
        Ok(json!({ "rolling": true }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use commonty_accounts_guests::access::Place;

    fn index(worlds: &[(u64, u64)]) -> Index {
        Index { worlds: worlds.iter().map(|(save, at)| World { version: format!("1:{save}"), save: *save, at: *at, bytes: 1 }).collect(), ..Index::default() }
    }

    fn zip_of(names: &[&str]) -> std::io::Cursor<Vec<u8>> {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for n in names {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b"x").unwrap();
        }
        let mut c = z.finish().unwrap();
        c.set_position(0);
        c
    }

    fn laid(kind: Uploads, names: &[&str]) -> Result<Vec<String>, String> {
        let out = repack(kind, "Midgard", zip_of(names), std::io::Cursor::new(Vec::new()))?;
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

    // a hostile zip writes nothing outside, and only games laid out for sure
    // take one
    #[test]
    fn an_uploaded_zip_that_climbs_out_is_refused() {
        for bad in ["../a", "world/../../a", "/etc/passwd"] {
            assert!(laid(Uploads::Java, &["level.dat", bad]).is_err(), "{bad}");
        }
        for other in ["minecraft-bedrock", "factorio", "satisfactory", "rust", "terraria-tshock"] {
            assert_eq!(Uploads::of(other), None);
        }
        assert!(repack(Uploads::Java, "", std::io::Cursor::new(b"not a zip".to_vec()), std::io::Cursor::new(Vec::new())).is_err());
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

    // a small zip that unpacks past the most a server takes stops there
    #[test]
    fn a_zip_bomb_is_refused_as_it_unpacks() {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let packed = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        z.start_file("level.dat", packed).unwrap();
        z.write_all(&vec![0u8; 1 << 20]).unwrap();
        let bomb = z.finish().unwrap().into_inner();
        assert!(bomb.len() < 1 << 14, "{}", bomb.len());
        let laid = |most| repack_within(most, Uploads::Java, "", std::io::Cursor::new(bomb.clone()), std::io::Cursor::new(Vec::new()));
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
        let out = repack(Uploads::Java, "", std::io::Cursor::new(many), std::io::Cursor::new(Vec::new()));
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
                Some("backups") => json!({ "backups": [{ "save": 9, "at": 900, "bytes": 3 }] }),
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
        fn sign_invites(&self, _: &str, _: &[[u8; 32]], _: &[[u8; 32]]) -> Result<(), String> {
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
        let listed = |games: &Games| games.newest_kept(&store, id).unwrap().map(|(v, _)| v);
        assert_eq!(listed(&games).as_deref(), Some("1:2"), "what storage has is listed");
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
