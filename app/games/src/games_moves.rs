//! A server moved to a box with room (games.md, Moving a server): the owner's
//! app carries the world. The controller says how far a move is; whenever this
//! app runs it goes on from there, so nothing of a move is kept on the device.
//! Here too: a new server from the last backup of one whose box is gone.
use crate::games::{next_number, settings_ask, Games, Known, Source, LOOK_WAIT};
use crate::games_worlds::{read_index, world_path, Index, PIECE_WAIT};
use commonty_games_core::catalogue::Game;
use commonty_games_core::settings::{is_credential, is_user_secret};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

/// the box's answer to one it was asked of, for the page
const NOT_WHOLE: &str = "the world did not arrive whole";
/// times a world is put in, or a box asked again, before a person is asked
const TRIES: u32 = 3;
const EVERY: Duration = Duration::from_secs(10);
/// how long the old box keeps its copy (the controller's own rule)
const LEFT_FOR: u64 = 30 * 86_400;
/// what the controller says of a server whose box cannot be reached
const NO_BOX: &str = "cannot be reached";

/// A server's settings as its box shows them to its owner, as the form of the
/// same server elsewhere: with the passwords and keys its form takes
pub fn carried(g: &Game, shown: &Value) -> Result<Value, String> {
    let mut form = shown["settings"].as_object().cloned().unwrap_or_default();
    let mut secrets = shown["secrets"].as_array().cloned().unwrap_or_default();
    for s in g.settings.iter().filter(|s| s.editable && (is_credential(s) || is_user_secret(s))) {
        // two may have one label: each is said in the form's order
        let Some(i) = secrets.iter().position(|x| x["label"] == s.label.as_str()) else { continue };
        form.insert(s.var.clone(), secrets.remove(i)["value"].clone());
    }
    settings_ask(&g.id, &json!({
        "settings": form,
        "updateOnStart": shown["update_on_start"],
        "autoStop": shown["auto_stop"]["enabled"],
        "autoStopMins": shown["auto_stop"]["after_secs"].as_f64().map(|s| s / 60.0),
        "backupMins": shown["backup_every_secs"].as_f64().map(|s| s / 60.0),
    }))
}

fn step(k: &Known) -> &str {
    k.entry.as_ref().and_then(|c| c["moving"]["step"].as_str()).unwrap_or_default()
}

/// The same server where its world is put in, by its own address there
fn there(k: &Known) -> Option<Known> {
    let m = &k.entry.as_ref()?["moving"];
    Some(Known {
        id: k.id.clone(), name: k.name.clone(), game: k.game.clone(), owner: None, thing: k.thing.clone(), place: k.place,
        node: m["node"].as_str()?.into(), carrier: Some(crate::games::key32(m["boxKey"].as_str()?)?), entry: None,
    })
}

/// The newest world of a server's list
pub(crate) fn newest(i: &Index, live: &[String]) -> Option<(String, u64)> {
    i.worlds.iter().filter(|w| live.contains(&w.version)).max_by_key(|w| (w.at, w.save)).map(|w| (w.version.clone(), w.at))
}

/// Whether the server's box is given up on by the controller too
pub(crate) fn unreachable(entry: &Value) -> bool {
    entry["move"]["no"].as_str().is_some_and(|w| w.contains(NO_BOX))
}

impl Games {
    /// The owner moves the server to the box the controller names, ends the
    /// move, or has it tried again
    pub(crate) fn moving(&'static self, src: &Arc<dyn Source>, id: &str, what: &str) -> Result<Value, String> {
        let k = self.known(&**src, id)?;
        k.entry.as_ref().ok_or("only the server's owner may")?;
        if what == "moveAgain" {
            self.carrying(&**src, |c| c.remove(id));
        } else {
            let ask = match what {
                "move" => json!({ "id": id, "do": "move", "sshKeys": [src.ssh_key()?] }),
                _ => json!({ "id": id, "do": "move-stay" }),
            };
            let c = src.controller("game-change", &ask).map_err(crate::games::said)?;
            self.moved_on(&**src, id, &c)?;
            self.carrying(&**src, |c| c.remove(id));
        }
        self.moves_on(src);
        Ok(json!({}))
    }

    /// Every move of this member's under way carried on, each by one worker
    pub(crate) fn moves_on(&'static self, src: &Arc<dyn Source>) {
        for id in self.under_move(&**src) {
            if self.carrying(&**src, |c| c.contains_key(&id) || c.insert(id.clone(), None).is_some()) != Some(false) {
                continue;
            }
            let s = src.clone();
            src.later(Box::new(move || self.carry(&s, &id)));
        }
    }

    fn carry(&'static self, src: &Arc<dyn Source>, id: &str) {
        let mut tries = 0;
        loop {
            // locked: the next sitting goes on from what the boxes have
            let Ok(k) = self.known(&**src, id) else { return };
            if step(&k).is_empty() {
                self.carrying(&**src, |c| c.remove(id));
                return;
            }
            if step(&k) == "filling" {
                match self.fill(&**src, &k) {
                    Ok(()) => self.carrying(&**src, |c| c.insert(id.into(), None)),
                    Err(e) => {
                        tries += u32::from(e.starts_with(NOT_WHOLE));
                        self.carrying(&**src, |c| c.insert(id.into(), Some(e)))
                    }
                };
                if tries >= TRIES {
                    // said on the page, with Try again and Keep it here
                    return;
                }
            }
            src.sleep(EVERY);
            self.list_later(src);
        }
    }

    /// One look at a move whose new box is ready to be given the world: what
    /// is there already is not done again
    fn fill(&self, src: &dyn Source, k: &Known) -> Result<(), String> {
        let to = there(k).ok_or("the controller names no new box")?;
        let ask = |at: &Known, v: Value| src.ask(&at.carrier.ok_or("the app has not found its box yet")?, &v, PIECE_WAIT);
        let node = |do_: Value| json!({ "node": to.node, "req": do_ });
        let st = ask(&to, node(json!({ "do": "status" })))?;
        if st["arrived"] == true {
            // refused before, it says so on the list; asked again all the same
            let c = src.controller("game-change", &json!({ "id": k.id, "do": "move-check" })).map_err(crate::games::said)?;
            self.moved_on(src, &k.id, &c)?;
            return match c["moveFailed"].as_str().filter(|w| !w.is_empty()) {
                Some(w) => Err(format!("{NOT_WHOLE}: {w}")),
                None => Ok(()),
            };
        }
        // the world as its old box left it, whole and in storage first
        let (version, sha256) = self.taken_out(src, k)?;
        if st["waiting"].is_string() {
            let g = crate::games::catalogue().game(&k.game).ok_or("a game the library does not know")?;
            let shown = ask(k, json!({ "node": k.node, "box": { "do": "settings" } }))?;
            self.give(src, &to, next_number(src.now(), &Value::Null), &carried(g, &shown)?)?;
            return Ok(());
        }
        if st["status"]["status"] == "failed" {
            return Err(format!("the game was not installed there: {}", st["status"]["why"].as_str().unwrap_or("it gave no reason")));
        }
        // the game is being installed there, or the world is being read back
        if st["arrival"] != "ready" {
            return Ok(());
        }
        let save = self.put_on(src, &to, &world_path(&k.id), &version, Some(&sha256))?;
        ask(&to, node(json!({ "do": "move-in", "save": save })))?;
        loop {
            src.sleep(Duration::from_secs(3));
            let st = src.ask(&to.carrier.ok_or("no box")?, &node(json!({ "do": "status" })), LOOK_WAIT)?;
            match st["arrival"].as_str() {
                Some("putting") => {}
                Some("ready") => return Err(format!("{NOT_WHOLE}: {}", st["notWhole"].as_str().unwrap_or_default())),
                _ => return Ok(()),
            }
        }
    }

    /// Where a server moved from: its old copy may go once its days are over
    /// and a backup of the new box is in storage
    pub(crate) fn clear_old(&self, src: &dyn Source, k: &Known, index: &Index) {
        let left = k.entry.as_ref().and_then(|c| c["left"].as_array().cloned()).unwrap_or_default();
        let over = |l: &Value| {
            let since = l["since"].as_u64().unwrap_or(u64::MAX);
            l["started"] == true && since.saturating_add(LEFT_FOR) < src.now() && index.worlds.iter().any(|w| w.save != 0 && w.at > since)
        };
        if left.is_empty() || !left.iter().all(over) {
            return;
        }
        match src.controller("game-change", &json!({ "id": k.id, "do": "move-clear" })) {
            Ok(c) => drop(self.moved_on(src, &k.id, &c)),
            Err(e) => eprintln!("games: the old copy of {} stays: {e}", k.id),
        }
    }

    /// A new server from the last backup of one whose box is gone: a server of
    /// its own, with the settings last seen. The old one is not touched
    pub(crate) fn start_from_backup(&'static self, src: &Arc<dyn Source>, id: &str) -> Result<Value, String> {
        let k = self.known(&**src, id)?;
        k.entry.as_ref().filter(|c| unreachable(c)).ok_or("its box can be reached: the server is there")?;
        let i = read_index(&**src, id)?.ok_or("no backup of it is in your storage")?;
        let (version, _) = newest(&i, &src.store_versions(&world_path(id))?).ok_or("no backup of it is in your storage")?;
        let g = crate::games::catalogue().game(&k.game).ok_or("a game the library does not know")?;
        let seen = self.settings_heard(&**src, id);
        // its world may go by a name set there: made without, the new server
        // would play another
        if !seen["settings"].is_object() {
            return Err("this device has not seen its settings. Start a new server, set it as the old one was, and put the backup on it under Worlds".into());
        }
        let settings = carried(g, &seen)?;
        let made = self.make(src, g, settings, "any", "")?;
        let new = made["id"].as_str().unwrap_or_default().to_string();
        self.put_kept(&**src, &new, Some((id.to_string(), version)));
        self.put_later(src, &new);
        Ok(made)
    }

    /// A kept world put on a new server once its box has it; carried on after
    /// a lock or a quit
    pub(crate) fn put_later(&'static self, src: &Arc<dyn Source>, id: &str) {
        let (s, id) = (src.clone(), id.to_string());
        src.later(Box::new(move || {
            for _ in 0..TRIES {
                let Some(world) = self.to_put(&*s, &id) else { return };
                let Some(k) = self.answers(&s, &id) else { return };
                if !self.roll_start(&*s, &id) {
                    return;
                }
                let r = self.rolled(&*s, &k, Ok(world));
                self.roll_end(&*s, &id, r.clone().err());
                if r.is_ok() {
                    return self.put_kept(&*s, &id, None);
                }
                s.sleep(EVERY);
            }
        }));
    }

    // the new server, once its box answers for it; None: not in a long while
    fn answers(&'static self, src: &Arc<dyn Source>, id: &str) -> Option<Known> {
        for _ in 0..180 {
            src.here()?;
            if let Ok(k) = self.known(&**src, id) {
                let status = json!({ "node": k.node, "req": { "do": "status" } });
                if k.carrier.is_some_and(|c| src.ask(&c, &status, LOOK_WAIT).is_ok_and(|st| st["spec"] == true)) {
                    return Some(k);
                }
            }
            src.sleep(EVERY);
            self.list_later(src);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::games::Invited;
    use crate::games_worlds::index_path;
    use base64::Engine;
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    const ID: &str = "00000000000000a1";
    const WORLD: &[u8] = b"the whole world of the server";

    fn hash(b: &[u8]) -> String {
        commonty_games_mods::sha256(b)
    }

    // the controller, the old box, the new one and the owner's storage: they
    // stay while the app is cut off and comes back
    #[derive(Default)]
    struct World {
        now: u64,
        step: String,
        failed: String,
        settings: Option<Value>,
        installing: u32,
        came: Vec<u8>,
        saved: Option<Vec<u8>>,
        arrival: String,
        not_whole: String,
        // times the new box finds the world damaged
        damaged: u32,
        home: u8,
        files: BTreeMap<String, Vec<Vec<u8>>>,
        kept: Option<Vec<u8>>,
        did: Vec<String>,
        left: Value,
        calls: u32,
    }

    struct Src {
        w: Arc<Mutex<World>>,
        dir: PathBuf,
        // the app is gone from this call on
        cut: Option<u32>,
    }

    impl Src {
        fn call(&self) -> Result<std::sync::MutexGuard<'_, World>, String> {
            let mut w = self.w.lock().unwrap();
            w.calls += 1;
            if self.cut.is_some_and(|n| w.calls > n) { Err("cut off".into()) } else { Ok(w) }
        }
        fn entry(w: &World) -> Value {
            let moving = if w.step.is_empty() { Value::Null } else {
                json!({ "step": w.step, "box": "home2", "boxKey": hex::encode([2u8; 32]), "ours": true, "node": "arriving.craft.ann" })
            };
            json!({ "id": ID, "name": "craft", "game": "minecraft", "boxKey": hex::encode([w.home; 32]), "running": w.step.is_empty(), "moving": moving, "moveFailed": w.failed, "left": w.left })
        }
    }

    impl Source for Src {
        fn me(&self) -> Result<(String, [u8; 32]), String> { Ok(("ann".into(), [1; 32])) }
        fn controller(&self, op: &str, p: &Value) -> Result<Value, String> {
            let mut w = self.call()?;
            if op == "games" {
                let next = match w.step.as_str() {
                    "stopping" => "making",
                    "making" => "filling",
                    // what the new box itself says of the world counts
                    "checking" if w.arrival == "whole" => {
                        w.home = 2;
                        ""
                    }
                    s => s,
                }.to_string();
                w.step = next;
                return Ok(json!({ "games": [Src::entry(&w)] }));
            }
            let what = p["do"].as_str().unwrap().to_string();
            w.did.push(what.clone());
            match what.as_str() {
                "move" => {
                    assert_eq!(p["sshKeys"], json!(["key"]));
                    w.step = "stopping".into();
                }
                "move-check" => {
                    assert_eq!(w.step, "filling");
                    w.step = "checking".into();
                }
                "move-stay" => w.step.clear(),
                "move-clear" => w.left = json!([]),
                other => panic!("{other}"),
            }
            Ok(Src::entry(&w))
        }
        fn ask(&self, carrier: &[u8; 32], a: &Value, _: Duration) -> Result<Value, String> {
            let mut w = self.call()?;
            let what = a["box"]["do"].as_str().or(a["req"]["do"].as_str()).unwrap().to_string();
            if *carrier == [1; 32] {
                assert_eq!(a["node"], "craft.ann");
                return Ok(match what.as_str() {
                    "status" => json!({ "vm": false, "spec": false }),
                    "backups" => json!({ "backups": [{ "save": 7, "at": 70, "bytes": WORLD.len(), "final": true, "sha256": hash(WORLD) }] }),
                    "backup-get" => {
                        let at = a["box"]["offset"].as_u64().unwrap() as usize;
                        json!({ "offset": at, "total": WORLD.len(), "end": true, "bytes_b64": base64::engine::general_purpose::STANDARD.encode(&WORLD[at..]) })
                    }
                    "settings" => json!({ "settings": { "MAX_PLAYERS": "9" }, "secrets": [], "auto_stop": { "enabled": false, "after_secs": 600 }, "backup_every_secs": 1800, "update_on_start": true }),
                    other => panic!("{other} asked of the old box"),
                });
            }
            assert_eq!(*carrier, [2; 32]);
            if w.home == 2 {
                return Ok(json!({ "vm": true, "spec": true, "status": { "status": "running" }, "backups": [] }));
            }
            assert_eq!((a["node"].as_str(), w.step.as_str()), (Some("arriving.craft.ann"), "filling"), "only by its own address, once the controller says it is ready");
            Ok(match what.as_str() {
                "status" if w.settings.is_none() => json!({ "vm": true, "spec": false, "waiting": "no settings yet" }),
                "status" => {
                    if w.arrival == "putting" {
                        w.arrival = if w.damaged > 0 { "ready" } else { "whole" }.into();
                        if w.damaged > 0 { w.not_whole = "level.dat is not on the disk as it came".into(); }
                        w.damaged = w.damaged.saturating_sub(1);
                    } else if w.installing > 0 {
                        w.installing -= 1;
                        if w.installing == 0 { w.arrival = "ready".into(); }
                    }
                    json!({ "vm": true, "spec": true, "status": { "status": "stopped" }, "arrival": w.arrival, "notWhole": w.not_whole, "arrived": w.arrival == "whole" })
                }
                "configure" => {
                    w.settings = Some(a["box"]["settings"].clone());
                    w.installing = 2;
                    json!({})
                }
                "backup-put" => {
                    let b = base64::engine::general_purpose::STANDARD.decode(a["box"]["bytes_b64"].as_str().unwrap()).unwrap();
                    if a["box"]["offset"] == 0 { w.came.clear(); }
                    assert_eq!(a["box"]["offset"], w.came.len());
                    w.came.extend(b);
                    if a["box"]["end"] != true { return Ok(json!({})); }
                    assert_eq!(a["box"]["sha256"], hash(&w.came), "the box checks the whole against its hash");
                    w.saved = Some(std::mem::take(&mut w.came));
                    json!({ "save": 1 })
                }
                "move-in" => {
                    assert_eq!(w.saved.as_deref(), Some(WORLD));
                    w.arrival = "putting".into();
                    json!({})
                }
                other => panic!("{other} asked of the new box"),
            })
        }
        fn invited(&self) -> Vec<Invited> { vec![] }
        fn players_of(&self, _: &str) -> Vec<(String, String, bool)> { vec![] }
        fn names(&self) -> BTreeMap<String, String> { BTreeMap::new() }
        fn members(&self) -> BTreeMap<String, String> { BTreeMap::new() }
        fn invites(&self, _: &str) -> Option<Value> { None }
        fn change_invites(&self, _: &str, _: [u8; 32], _: commonty_app_device::invites::Stand) -> Result<(), String> { Err("no".into()) }
        fn poke(&self, _: &str, _: u16) -> Result<(), String> { Err("no".into()) }
        fn ssh_key(&self) -> Result<String, String> { Ok("key".into()) }
        fn mods_get(&self, _: &str) -> Result<Vec<u8>, String> { Err("no".into()) }
        fn kept(&self) -> Result<Option<Vec<u8>>, String> { Ok(self.w.lock().unwrap().kept.clone()) }
        fn keep(&self, b: &[u8]) { self.w.lock().unwrap().kept = Some(b.to_vec()); }
        fn here(&self) -> Option<u64> { self.cut.is_none_or(|n| self.w.lock().unwrap().calls <= n).then_some(1) }
        fn store_read(&self, path: &str) -> Result<Option<Vec<u8>>, String> { Ok(self.call()?.files.get(path).and_then(|l| l.last().cloned())) }
        fn store_write(&self, path: &str, b: &[u8]) -> Result<(), String> {
            self.call()?.files.entry(path.into()).or_default().push(b.to_vec());
            Ok(())
        }
        fn store_put(&self, path: &str, file: &Path) -> Result<String, String> {
            let mut w = self.call()?;
            let l = w.files.entry(path.into()).or_default();
            l.push(std::fs::read(file).unwrap());
            Ok(format!("1:{}", l.len()))
        }
        fn store_versions(&self, path: &str) -> Result<Vec<String>, String> { Ok((1..=self.call()?.files.get(path).map_or(0, Vec::len)).rev().map(|i| format!("1:{i}")).collect()) }
        fn store_history(&self, _: &str) -> Result<Vec<(String, u64, u64)>, String> { Ok(vec![]) }
        fn store_piece(&self, path: &str, version: &str, offset: u64, len: usize) -> Result<(Vec<u8>, u64), String> {
            let w = self.call()?;
            let n: usize = version.strip_prefix("1:").unwrap().parse().unwrap();
            let b = &w.files[path][n - 1];
            let at = offset as usize;
            Ok((b[at..b.len().min(at + len)].to_vec(), b.len() as u64))
        }
        fn store_list(&self, _: &str) -> Vec<String> { vec![] }
        fn scratch(&self) -> Result<PathBuf, String> { Ok(self.dir.clone()) }
        fn now(&self) -> u64 { self.w.lock().unwrap().now }
        fn later(&self, f: Box<dyn FnOnce() + Send>) { f() }
        fn sleep(&self, d: Duration) { self.w.lock().unwrap().now += d.as_secs(); }
    }

    fn app(w: &Arc<Mutex<World>>, dir: &Path, cut: Option<u32>) -> (&'static Games, Arc<dyn Source>) {
        w.lock().unwrap().calls = 0;
        (Box::leak(Box::default()), Arc::new(Src { w: w.clone(), dir: dir.to_path_buf(), cut }))
    }

    fn asks(g: &'static Games, s: &Arc<dyn Source>, a: Value) -> Result<Value, String> {
        g.handle(s.clone(), &a)
    }

    fn whole(w: &World) {
        assert_eq!((w.home, w.step.as_str()), (2, ""));
        assert_eq!(w.saved.as_deref(), Some(WORLD));
        assert!(w.files[&world_path(ID)].iter().all(|v| v == WORLD), "in storage as the old box had it");
        assert!(w.files.contains_key(&index_path(ID)));
        let s = w.settings.as_ref().unwrap();
        assert_eq!((s["settings"]["MAX_PLAYERS"].as_str(), s["auto_stop"].as_bool(), s["backup_every_secs"].as_u64()), (Some("9"), Some(false), Some(1800)));
    }

    // the app gone after each thing it does, whatever it was: the next one
    // brings the server over with its whole world, and the controller is asked
    // to change its home only once the new box has it
    #[test]
    fn a_move_cut_off_anywhere_is_carried_on() {
        let tmp = tempfile::tempdir().unwrap();
        let fresh = || Arc::new(Mutex::new(World { home: 1, now: 1_000_000, ..World::default() }));
        let w = fresh();
        let (g, s) = app(&w, tmp.path(), None);
        asks(g, &s, json!({ "do": "servers" })).unwrap();
        asks(g, &s, json!({ "do": "move", "id": ID })).unwrap();
        whole(&w.lock().unwrap());
        let all = w.lock().unwrap().calls;
        assert!(all > 15, "{all}");
        for n in 1..all {
            let w = fresh();
            let (g, s) = app(&w, tmp.path(), Some(n));
            let _ = asks(g, &s, json!({ "do": "servers" }));
            let _ = asks(g, &s, json!({ "do": "move", "id": ID }));
            {
                let w = w.lock().unwrap();
                assert!(w.home == 1 || w.arrival == "whole", "cut after {n}");
            }
            // the app started again; one cut off before it asked for the
            // move has nothing to carry on
            let (g, s) = app(&w, tmp.path(), None);
            asks(g, &s, json!({ "do": "servers" })).unwrap();
            if !w.lock().unwrap().did.contains(&"move".to_string()) {
                asks(g, &s, json!({ "do": "move", "id": ID })).unwrap();
            }
            whole(&w.lock().unwrap());
        }
    }

    // a world that is not whole there is put in again, and after three times
    // the page says so and its owner decides
    #[test]
    fn a_world_that_did_not_come_whole_never_becomes_the_server() {
        let tmp = tempfile::tempdir().unwrap();
        for (damaged, over) in [(2, true), (3, false)] {
            let w = Arc::new(Mutex::new(World { home: 1, now: 1_000_000, damaged, ..World::default() }));
            let (g, s) = app(&w, tmp.path(), None);
            asks(g, &s, json!({ "do": "servers" })).unwrap();
            asks(g, &s, json!({ "do": "move", "id": ID })).unwrap();
            if over {
                whole(&w.lock().unwrap());
                continue;
            }
            assert_eq!(w.lock().unwrap().home, 1);
            let p = asks(g, &s, json!({ "do": "server", "id": ID })).unwrap();
            assert!(p["moving"]["said"].as_str().unwrap().contains("level.dat"), "{p}");
            assert_eq!(p["can"]["start"], Value::Null, "nothing starts it meanwhile");
            asks(g, &s, json!({ "do": "moveStay", "id": ID })).unwrap();
            assert_eq!(asks(g, &s, json!({ "do": "server", "id": ID })).unwrap()["moving"], Value::Null);
            assert_eq!(w.lock().unwrap().home, 1);
        }
    }

    // the old copy goes only after its days, with the server started and a
    // backup made on the new box in storage
    #[test]
    fn the_old_copy_waits_for_a_backup_of_the_new_box() {
        let tmp = tempfile::tempdir().unwrap();
        let w = Arc::new(Mutex::new(World { home: 1, now: 9_000_000, ..World::default() }));
        let (g, s) = app(&w, tmp.path(), None);
        asks(g, &s, json!({ "do": "servers" })).unwrap();
        asks(g, &s, json!({ "do": "move", "id": ID })).unwrap();
        // its one backup in storage was made at 70
        let left = |since: u64, started: bool| json!([{ "box": "home1", "since": since, "started": started }]);
        let now = w.lock().unwrap().now;
        for (l, goes) in [(left(100, true), false), (left(60, false), false), (left(now, true), false), (left(60, true), true)] {
            w.lock().unwrap().left = l.clone();
            let (g, s) = app(&w, tmp.path(), None);
            g.load_for(&s).unwrap();
            g.worlds_pass(&s, None);
            assert_eq!(w.lock().unwrap().left == json!([]), goes, "{l}");
        }
    }

    // passwords and keys go along by the names the form has for them, and
    // nothing the form does not take
    #[test]
    fn the_settings_go_along_with_the_passwords() {
        let g = crate::games::catalogue().games.iter().find(|g| g.settings.iter().any(|s| s.editable && is_credential(s))).unwrap();
        let s = g.settings.iter().find(|s| s.editable && is_credential(s)).unwrap();
        let c = carried(g, &json!({ "settings": {}, "secrets": [{ "label": s.label, "value": "theirs-1234" }, { "label": "RCON password", "value": "x" }], "auto_stop": {} })).unwrap();
        assert_eq!(c["settings"], json!({ s.var.clone(): "theirs-1234" }));
    }
}
