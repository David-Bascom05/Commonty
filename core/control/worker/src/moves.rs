//! A game server moved to a box with room (docs/design/games.md, Moving a
//! server). A server has one home, the only box that is ever told to run its
//! world. A move shuts it down there, makes a second one ready on the new box
//! under an address of its own, where its owner's app puts the world, and
//! changes the home in one step once the new box said that it read the whole
//! world back. Until then an end, whoever makes it, leaves the server at home,
//! stopped and whole. What the old box holds stays in its Trash.
use crate::compute::{Candidate, Computers, Kept, Policy, KIND_GAME, MOST_WAITING};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

/// what a box's release says when it can take part in a move
pub const CAPABILITY: &str = "games-move";
/// what the second server's name begins with until it is the server: a label
/// before the server's own, which no member can name anything
pub const ARRIVING: &str = "arriving.";
/// an order a box refused about what it holds of a moved server is sent again
/// after this long
pub const RETRY: u64 = 3600;
/// the old box's copy stays in its Trash at least this long
pub const LEFT_FOR: u64 = 30 * 86_400;

/// How far a move is. Each step begins only when a box confirmed the last
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    /// the home was told to shut it down and take its world out
    Stopping,
    /// the home did, and keeps it off
    Stopped,
    /// the new box was told to make it
    Making,
    /// it runs there with its game stopped: the owner's app puts the world in
    Filling,
    /// the new box was asked whether it read the whole world back
    Checking,
    /// it did
    Checked,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Move {
    pub step: Step,
    pub to: u64,
    pub to_key: String,
    /// the new box is the member's own
    pub to_ours: bool,
    /// the member's label on the networks, and the asking device's SSH keys
    pub member: String,
    pub ssh_keys: Vec<String>,
    pub since: u64,
    /// why it ends, for `settle_moves` to end it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
}

/// What is to become of what a box still holds of a server whose home it is
/// not
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Fate {
    /// a home it moved away from: kept in the box's Trash
    Trash,
    /// one made ready for a move that ended: gone, it never was the server
    Discard,
    /// gone for good, by way of the Trash
    Purge,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Left {
    pub server: String,
    pub owner: String,
    pub box_id: u64,
    pub box_key: String,
    pub fate: Fate,
    pub since: u64,
    /// the box said it is in its Trash
    #[serde(default)]
    pub trashed: bool,
    /// the server has started on its new box
    #[serde(default)]
    pub started: bool,
    /// when its order was last sent
    #[serde(default)]
    pub asked: u64,
}

/// What `Kept` holds of a move, stored beside it
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OfMove {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    moving: Option<Move>,
    #[serde(default)]
    staying: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    failed: String,
}

/// `Computers` as stored. A controller from before moves refuses a table and
/// a server's field it does not know, and there must be a way back to it: what
/// moves add is beside them, where it is passed over, and only when there is any
#[derive(Clone, Serialize, Deserialize)]
pub struct Stored {
    kept: BTreeMap<String, Kept>,
    boxes: BTreeMap<String, crate::compute::BoxOrders>,
    #[serde(default)]
    closed_seen: BTreeMap<String, (u64, u64)>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    moves: BTreeMap<String, OfMove>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    left: BTreeMap<String, Left>,
}

/// `moves` and `left` are in one record with the rest of the controller's
/// state, 256 KiB at most: no move begins once they are this large
pub const MOVES_MAX: usize = 96 * 1024;

fn of_moves(kept: &BTreeMap<String, Kept>) -> BTreeMap<String, OfMove> {
    kept.iter()
        .filter(|(_, k)| k.moving.is_some() || k.staying || !k.move_failed.is_empty())
        .map(|(id, k)| (id.clone(), OfMove { moving: k.moving.clone(), staying: k.staying, failed: k.move_failed.clone() }))
        .collect()
}

impl From<Computers> for Stored {
    fn from(c: Computers) -> Stored {
        Stored { moves: of_moves(&c.kept), kept: c.kept, boxes: c.boxes, closed_seen: c.closed_seen, left: c.left }
    }
}

impl From<Stored> for Computers {
    fn from(s: Stored) -> Computers {
        let mut c = Computers { kept: s.kept, boxes: s.boxes, closed_seen: s.closed_seen, left: s.left, ..Computers::default() };
        for (id, m) in s.moves {
            if let Some(k) = c.kept.get_mut(&id) {
                (k.moving, k.staying, k.move_failed) = (m.moving, m.staying, m.failed);
            }
        }
        c
    }
}

impl Left {
    fn order(&self) -> Option<&'static str> {
        match self.fate {
            Fate::Discard => Some("discard"),
            Fate::Trash | Fate::Purge if !self.trashed => Some("delete"),
            Fate::Trash => None,
            Fate::Purge => Some("purge"),
        }
    }
}

/// An address the engine gives a box, or takes back
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placing {
    pub owner: String,
    pub name: String,
    /// None: it is gone
    pub on: Option<String>,
}

fn left_at(id: &str, box_id: u64) -> String {
    format!("{id}/{box_id}")
}

pub fn can(capabilities: &[String]) -> bool {
    capabilities.iter().any(|c| c == CAPABILITY)
}

fn order_id(order: &str) -> Option<(String, String)> {
    let v: serde_json::Value = serde_json::from_str(order).ok()?;
    let id = v["id"].as_str().or_else(|| v["settings"]["id"].as_str())?;
    Some((v["do"].as_str()?.into(), id.into()))
}

impl Computers {
    /// The boxes the server may move to: any but its home and those that
    /// still hold something of it
    fn may_take(&self, id: &str, k: &Kept, boxes: &[Candidate]) -> Vec<Candidate> {
        boxes.iter().filter(|b| b.id != k.box_id && can(&b.capabilities) && !self.left.contains_key(&left_at(id, b.id))).cloned().collect()
    }

    /// Where the server would move now, or why it cannot
    pub fn move_to(&self, id: &str, boxes: &[Candidate], policy: &Policy) -> Result<Candidate, String> {
        let k = self.kept.get(id).filter(|k| k.kind == KIND_GAME).ok_or("no game server of yours by that id")?;
        let home = boxes.iter().find(|b| b.id == k.box_id && b.active);
        // nobody can know whether it still runs there
        let home = home.ok_or("its box cannot be reached, so it stays there: start a new server from its last backup instead")?;
        if !can(&home.capabilities) {
            return Err("its box needs an update first".into());
        }
        let others = self.may_take(id, k, boxes);
        if others.is_empty() {
            return Err(match self.left_of(id).next() {
                Some(_) => "no other box can take it: the one it came from still keeps its old copy".into(),
                None => "no other box can take it yet".into(),
            });
        }
        self.choose_for(&k.owner, k.held(), k.mine_only, crate::games::chipped(k), Some(id), &others, policy).cloned()
    }

    /// Its owner moves it: its home is told to shut it down, the new box's
    /// room is held from now on
    #[allow(clippy::too_many_arguments)]
    pub fn move_game(&mut self, owner: &[u8; 32], member: &str, id: &str, ssh_keys: &[String], boxes: &[Candidate], policy: &Policy, now: u64) -> Result<Kept, String> {
        let owner_hex = hex::encode(owner);
        self.settle_resizes(now);
        let k = self.kept.get(id).filter(|k| k.owner == owner_hex && k.kind == KIND_GAME).cloned().ok_or("no game server of yours by that id")?;
        crate::games::keys_ok(ssh_keys)?;
        if k.moving.is_some() {
            return Err("that server is moving already".into());
        }
        if k.trashed != 0 || k.purging || k.closing {
            return Err("that server is in Trash".into());
        }
        if k.unmade {
            return Err("its box could not make it: delete it and make another".into());
        }
        if k.resizing.is_some() || k.staying || self.pending(id, &k).is_some() {
            return Err("its box has not answered its last order yet".into());
        }
        let member = crate::compute::label(member);
        if member.is_empty() {
            return Err("your name makes no network name".into());
        }
        let size = |v: Result<String, serde_json::Error>| v.map_or(usize::MAX, |s| s.len());
        let (moves, left) = (size(serde_json::to_string(&of_moves(&self.kept))), size(serde_json::to_string(&self.left)));
        if moves.saturating_add(left) > MOVES_MAX {
            return Err("too many servers move at the moment, so it stays: ask again in some days".into());
        }
        let to = self.move_to(id, boxes, policy)?;
        self.push(k.box_id, &k.box_key, json!({ "do": "leave", "id": id }), now)?;
        let moving = Move { step: Step::Stopping, to: to.id, to_key: to.key, to_ours: to.ours, member, ssh_keys: ssh_keys.to_vec(), since: now, end: None };
        let k = Kept { running: false, moving: Some(moving), move_failed: String::new(), ..k };
        self.kept.insert(id.into(), k.clone());
        Ok(k)
    }

    /// The owner's app put the world on the new box: it is asked whether it
    /// read the whole of it back
    pub fn check_move(&mut self, owner: &[u8; 32], id: &str, now: u64) -> Result<Kept, String> {
        let mut k = self.moved_of(owner, id)?;
        let m = k.moving.as_mut().expect("moving");
        match m.step {
            Step::Filling => {}
            // asked again by an app that did not hear the answer
            Step::Checking | Step::Checked => return Ok(k),
            _ => return Err("its new box is not ready yet".into()),
        }
        m.step = Step::Checking;
        let settings = Self::game_settings(id, &k, &k.moving.as_ref().expect("moving").member);
        let (to, key) = k.moving.as_ref().map(|m| (m.to, m.to_key.clone())).expect("moving");
        self.push(to, &key, json!({ "do": "arrive", "settings": settings }), now)?;
        k.move_failed.clear();
        self.kept.insert(id.into(), k.clone());
        Ok(k)
    }

    /// The owner ends the move: the server is at home, stopped and whole
    pub fn stay(&mut self, owner: &[u8; 32], id: &str, now: u64) -> Result<Kept, String> {
        let k = self.moved_of(owner, id)?;
        // said by the new box already: `settle_moves` changes the home
        if k.moving.as_ref().is_some_and(|m| m.step == Step::Checked) {
            return Err("it has moved already".into());
        }
        self.end_move(id, "", now);
        Ok(self.kept[id].clone())
    }

    /// The owner's app has the new box's first backup in storage: the copy the
    /// old box kept goes, once it had its days and the server has started
    pub fn clear_left(&mut self, owner: &[u8; 32], id: &str, now: u64) -> Result<Kept, String> {
        let owner_hex = hex::encode(owner);
        let k = self.kept.get(id).filter(|k| k.owner == owner_hex && k.kind == KIND_GAME).cloned().ok_or("no game server of yours by that id")?;
        for l in self.left.values_mut().filter(|l| l.server == id && l.fate == Fate::Trash) {
            if !l.started || l.since.saturating_add(LEFT_FOR) > now {
                return Err("the copy on its old box stays 30 days".into());
            }
            l.fate = Fate::Purge;
            l.asked = 0;
        }
        self.settle_left(now);
        Ok(k)
    }

    fn moved_of(&self, owner: &[u8; 32], id: &str) -> Result<Kept, String> {
        let owner_hex = hex::encode(owner);
        self.kept.get(id).filter(|k| k.owner == owner_hex && k.moving.is_some()).cloned().ok_or_else(|| "that server is not moving".into())
    }

    /// The boxes that hold something of the server beside its home
    pub fn left_of<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Left> {
        self.left.values().filter(move |l| l.server == id)
    }

    /// The move of `id` ends before its home changed. Its orders not taken yet
    /// go, its home lets it start again, and what the new box made of it goes
    pub(crate) fn end_move(&mut self, id: &str, why: &str, now: u64) {
        let Some(k) = self.kept.get_mut(id) else { return };
        let Some(m) = k.moving.take() else { return };
        k.move_failed = why.chars().filter(|c| !c.is_control()).take(crate::compute::FAILED_MAX).collect();
        k.staying = true;
        let (owner, name, home, home_key) = (k.owner.clone(), k.name.clone(), k.box_id, k.box_key.clone());
        self.unsend(home, id, &["leave"]);
        self.push_anyway(home, &home_key, json!({ "do": "stay", "id": id }), now);
        if !matches!(m.step, Step::Stopping | Step::Stopped) {
            self.unsend(m.to, id, &["create", "start", "arrive"]);
            self.leave_there(id, &owner, m.to, &m.to_key, Fate::Discard, now);
            self.placing.push(Placing { owner, name: format!("{ARRIVING}{name}"), on: None });
        }
    }

    fn unsend(&mut self, box_id: u64, id: &str, what: &[&str]) {
        if let Some(o) = self.boxes.get_mut(&box_id.to_string()) {
            o.waiting.retain(|w| !order_id(&w.order).is_some_and(|(d, i)| i == id && what.contains(&d.as_str())));
        }
    }

    fn leave_there(&mut self, id: &str, owner: &str, box_id: u64, box_key: &str, fate: Fate, now: u64) {
        let l = Left { server: id.into(), owner: owner.into(), box_id, box_key: box_key.into(), fate, since: now, trashed: false, started: false, asked: 0 };
        self.left.insert(left_at(id, box_id), l);
        self.settle_left(now);
    }

    /// Everything the member's servers left on other boxes goes for good
    pub(crate) fn purge_left(&mut self, of: impl Fn(&Left) -> bool, now: u64) {
        for l in self.left.values_mut().filter(|l| l.fate == Fate::Trash && of(l)) {
            l.fate = Fate::Purge;
            l.asked = 0;
        }
        self.settle_left(now);
    }

    fn sent(&self, box_id: u64, id: &str, what: &[&str], now: u64) -> bool {
        self.boxes.get(&box_id.to_string()).is_some_and(|o| {
            o.waiting.iter().filter(|w| w.live(now)).any(|w| order_id(&w.order).is_some_and(|(d, i)| i == id && what.contains(&d.as_str())))
        })
    }

    /// What boxes hold of servers whose home they are not: each is told what
    /// becomes of it until it says it did
    pub(crate) fn settle_left(&mut self, now: u64) {
        let due: Vec<(String, &'static str)> = self
            .left
            .iter()
            .filter_map(|(at, l)| Some((at, l, l.order()?)))
            .filter(|(_, l, what)| l.asked.saturating_add(if l.asked == 0 { 0 } else { RETRY }) <= now && !self.sent(l.box_id, &l.server, &[what], now))
            .map(|(at, _, what)| (at.clone(), what))
            .collect();
        for (at, what) in due {
            let l = self.left.get_mut(&at).expect("listed");
            l.asked = now;
            let (server, box_id, key) = (l.server.clone(), l.box_id, l.box_key.clone());
            self.push_anyway(box_id, &key, json!({ "do": what, "id": server }), now);
        }
    }

    /// What box `box_id` said of an order that is a move's: true when it was.
    /// Nothing is ordered here: `settle_moves` goes on from what is kept
    pub(crate) fn move_heard(&mut self, box_id: u64, id: &str, what: &str, d: &crate::compute::Done, more: bool) -> bool {
        let refused = d.error.as_ref().map(|e| if e.is_empty() { "its box gave no reason".to_string() } else { e.clone() });
        let at = left_at(id, box_id);
        if let Some(l) = self.left.get_mut(&at) {
            // one it has not is what was asked for
            let none_there = !d.unknown && refused.as_ref().is_some_and(|e| e.starts_with("no computer"));
            if refused.is_none() || none_there {
                match (l.fate, what) {
                    (Fate::Discard, "discard") | (Fate::Purge, "purge") => {
                        self.left.remove(&at);
                    }
                    (_, "delete") if none_there => {
                        self.left.remove(&at);
                    }
                    (_, "delete") => {
                        l.trashed = true;
                        l.asked = 0;
                    }
                    _ => {}
                }
            }
            return true;
        }
        let Some(k) = self.kept.get_mut(id) else { return false };
        if k.box_id == box_id && what == "stay" {
            // busy, or no answer: asked again. Any other refusal is of one
            // that keeps nothing off
            k.staying = d.unknown || refused.is_some_and(|e| e.contains("busy"));
            return true;
        }
        if k.box_id == box_id && what == "start" && refused.is_none() && !more {
            for l in self.left.values_mut().filter(|l| l.server == id) {
                l.started = true;
            }
        }
        // its home keeps it off for a move that is not known here any more (a
        // controller from before moves ran in between): it may start again
        if k.moving.is_none() && k.box_id == box_id && what == "start" && refused.as_ref().is_some_and(|e| e.contains("moving to another box")) {
            k.staying = true;
        }
        let Some(m) = k.moving.as_mut() else { return false };
        match (what, m.step) {
            ("leave", Step::Stopping) if k.box_id == box_id => match refused {
                None => m.step = Step::Stopped,
                Some(e) => m.end = Some(e),
            },
            ("create" | "start", Step::Making) if m.to == box_id => match refused {
                None if what == "start" => m.step = Step::Filling,
                None => {}
                // what refused to be made is not there to start: the first
                // reason is the one
                Some(e) => m.end = m.end.take().or(Some(e)),
            },
            ("arrive", Step::Checking) if m.to == box_id => match refused {
                None => m.step = Step::Checked,
                // the app may put the world in again; the owner may end it
                Some(e) => {
                    m.step = Step::Filling;
                    k.move_failed = e.chars().filter(|c| !c.is_control()).take(crate::compute::FAILED_MAX).collect();
                }
            },
            _ => return m.to == box_id,
        }
        true
    }

    /// Each move goes on from what its boxes confirmed, ends when one refused
    /// or never answered, or changes the server's home: its box, its address
    /// and what the old box keeps, in one step. Returns whether anything
    /// changed; `placing` says which addresses did
    pub fn settle_moves(&mut self, now: u64) -> bool {
        self.settle_left(now);
        let ids: Vec<String> = self.kept.iter().filter(|(_, k)| k.moving.is_some() || k.staying).map(|(id, _)| id.clone()).collect();
        let mut any = false;
        for id in ids {
            let k = self.kept[&id].clone();
            let Some(m) = k.moving.clone() else {
                // its box refused to let it start again: asked again
                if !self.sent(k.box_id, &id, &["stay"], now) {
                    self.push_anyway(k.box_id, &k.box_key, json!({ "do": "stay", "id": id }), now);
                    any = true;
                }
                continue;
            };
            if let Some(why) = &m.end {
                self.end_move(&id, why, now);
                any = true;
                continue;
            }
            let silent = match m.step {
                Step::Stopping => !self.sent(k.box_id, &id, &["leave"], now),
                Step::Making => !self.sent(m.to, &id, &["start"], now),
                Step::Checking => !self.sent(m.to, &id, &["arrive"], now),
                _ => false,
            };
            if silent {
                self.end_move(&id, "a box never answered", now);
                any = true;
                continue;
            }
            match m.step {
                Step::Stopped => any |= self.make_there(&id, &k, &m, now),
                Step::Checked => {
                    self.change_home(&id, &k, &m, now);
                    any = true;
                }
                _ => {}
            }
        }
        any
    }

    // the home confirmed that it is off and its world out: made on the new box
    fn make_there(&mut self, id: &str, k: &Kept, m: &Move, now: u64) -> bool {
        let waiting = self.boxes.get(&m.to.to_string()).map_or(0, |o| o.waiting.iter().filter(|w| w.live(now)).count());
        if waiting + 2 > MOST_WAITING {
            return false;
        }
        let there = Kept { name: format!("{ARRIVING}{}", k.name), ..k.clone() };
        let mut settings = Self::game_settings(id, &there, &m.member);
        settings["name"] = json!(k.name);
        let create = json!({ "do": "create", "settings": settings, "user": crate::games::LOGIN, "ssh_keys": m.ssh_keys, "arriving": true });
        for o in [create, json!({ "do": "start", "id": id })] {
            if self.push(m.to, &m.to_key, o, now).is_err() {
                return false;
            }
        }
        self.placing.push(Placing { owner: k.owner.clone(), name: there.name, on: Some(m.to_key.clone()) });
        if let Some(m) = self.kept.get_mut(id).and_then(|k| k.moving.as_mut()) {
            m.step = Step::Making;
        }
        true
    }

    // the new box read the whole world back: it is the home from here on
    fn change_home(&mut self, id: &str, k: &Kept, m: &Move, now: u64) {
        let new = Kept {
            box_id: m.to,
            box_key: m.to_key.clone(),
            ours: m.to_ours,
            running: true,
            moving: None,
            staying: false,
            failed: String::new(),
            resize_failed: false,
            move_failed: String::new(),
            ..k.clone()
        };
        self.kept.insert(id.into(), new);
        self.push_anyway(m.to, &m.to_key, json!({ "do": "start", "id": id }), now);
        self.leave_there(id, &k.owner, k.box_id, &k.box_key, Fate::Trash, now);
        self.placing.push(Placing { owner: k.owner.clone(), name: format!("{ARRIVING}{}", k.name), on: None });
        self.placing.push(Placing { owner: k.owner.clone(), name: k.name.clone(), on: Some(m.to_key.clone()) });
        // chip-ins may have gone meanwhile: what it takes is looked at again
        self.refused_resizes.insert(id.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compute::{Done, Res};
    use crate::games::GameAsk;
    use std::collections::BTreeMap;

    const GIB: u64 = 1 << 30;
    const A: [u8; 32] = [1; 32];
    const ID: &str = "0123456789abcdef";
    const SSH: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri";
    const HOME: u64 = 5;
    const ATTIC: u64 = 6;

    fn cand(id: u64) -> Candidate {
        Candidate {
            id,
            key: hex::encode([id as u8; 32]),
            name: format!("home{id}"),
            active: true,
            ours: true,
            genuine: false,
            capabilities: vec!["compute".into(), CAPABILITY.into(), "compute-cpu:16000".into(), "compute-memory:65536".into()],
            kvm: true,
            images: vec!["games".into()],
            jobs: Default::default(),
        }
    }

    /// One box as far as a move goes: what commonty-compute-box does with the
    /// orders (its own tests hold it to this)
    #[derive(Clone, Debug, Default)]
    struct There {
        world: Option<u32>,
        running: bool,
        off: bool,
        arriving: bool,
        read_back: bool,
        trash: Option<u32>,
    }

    struct Fleet {
        c: Computers,
        boxes: BTreeMap<u64, There>,
        // boxes that take no orders now
        away: Vec<u64>,
        now: u64,
    }

    impl Fleet {
        fn new() -> Fleet {
            let mut c = Computers::default();
            let ask = GameAsk { id: ID.into(), name: "craft".into(), game: "minecraft".into(), cpu_millis: 1000, memory: 2 * GIB, disk: 16 * GIB, place: "any".into(), ssh_keys: vec![SSH.into()] };
            c.create_game(&A, "alice", &ask, &cand(HOME), 100).unwrap();
            let mut f = Fleet { c, boxes: [(HOME, There::default()), (ATTIC, There::default())].into(), away: vec![], now: 100 };
            while f.step() {}
            f
        }

        /// The next order any box has waiting is done and answered; false
        /// when none is left
        fn step(&mut self) -> bool {
            self.c.settle_moves(self.now);
            for (id, o) in self.c.boxes.clone() {
                let id: u64 = id.parse().unwrap();
                let Some(w) = o.waiting.first().filter(|_| !self.away.contains(&id)) else { continue };
                let v: serde_json::Value = serde_json::from_str(&w.order).unwrap();
                let error = self.does(id, &v).err();
                self.c.outcomes(id, &[Done { seq: w.seq, error, unknown: false }]).unwrap();
                self.c.settle_moves(self.now);
                self.holds_true();
                return true;
            }
            false
        }

        fn does(&mut self, id: u64, v: &serde_json::Value) -> Result<(), String> {
            let b = self.boxes.get_mut(&id).unwrap();
            let here = b.world.is_some() || b.arriving;
            match v["do"].as_str().unwrap() {
                "create" if here => return Err("that computer is already on this box".into()),
                // the server's first make plays the world the tests follow
                "create" => *b = There { world: Some(if v["arriving"] == true { 0 } else { 7 }), arriving: v["arriving"] == true, ..Default::default() },
                _ if !here && b.trash.is_none() => return Err("no computer here".into()),
                "start" if b.off => return Err("that server is moving to another box".into()),
                "start" if b.trash.is_some() => return Err("that computer is in Trash".into()),
                "start" => b.running = true,
                "stop" => b.running = false,
                "leave" => (b.running, b.off) = (false, true),
                "stay" => b.off = false,
                "arrive" if !b.arriving => {}
                "arrive" if !b.read_back => return Err("the world has not come whole".into()),
                "arrive" => (b.running, b.arriving) = (false, false),
                "discard" => *b = There::default(),
                "delete" => (b.trash, b.world, b.running) = (b.world, None, false),
                "purge" => *b = There::default(),
                other => panic!("{other}"),
            }
            Ok(())
        }

        /// The rule above all others, whatever happened: the world is at home
        /// or in the Trash of its last home, and no two boxes run it
        fn holds_true(&self) {
            let k = &self.c.kept[ID];
            let playing: Vec<u64> = self.boxes.iter().filter(|(_, b)| b.running && !b.arriving).map(|(id, _)| *id).collect();
            assert!(playing.len() <= 1 && playing.iter().all(|b| *b == k.box_id), "{:?}", self.boxes);
            assert_eq!(self.boxes[&k.box_id].world, Some(7), "the home has the world: {:?}", self.boxes);
        }

        fn go(&mut self) {
            self.c.move_game(&A, "alice", ID, &[SSH.into()], &[cand(HOME), cand(ATTIC)], &Policy::default(), self.now).unwrap();
        }

        fn at(&self) -> Option<Step> {
            self.c.kept[ID].moving.as_ref().map(|m| m.step)
        }

        /// The app puts the world in and has it checked, once it may
        fn app(&mut self) {
            if self.at() == Some(Step::Filling) {
                let b = self.boxes.get_mut(&ATTIC).unwrap();
                (b.world, b.read_back) = (Some(7), true);
                self.c.check_move(&A, ID, self.now).unwrap();
            }
        }

        /// One thing more happens: a box answers, or the app does its part
        fn onward(&mut self) -> bool {
            let before = self.at();
            if before == Some(Step::Filling) {
                self.app();
                return true;
            }
            self.step()
        }
    }

    // steps from the ask to the new box's start
    fn length() -> usize {
        let mut f = Fleet::new();
        f.go();
        let mut n = 0;
        while f.onward() {
            n += 1;
        }
        n
    }

    #[test]
    fn a_server_moves_with_its_world_and_its_address_in_one_step() {
        let mut f = Fleet::new();
        f.c.placing.clear();
        f.go();
        assert_eq!((f.at(), f.c.kept[ID].running), (Some(Step::Stopping), false));
        assert_eq!(f.c.running_on(ATTIC).memory, 2 * GIB + crate::compute::OVERHEAD, "the new box's room is held");
        assert_eq!(f.c.running_on(HOME), Res::default());
        assert!(!f.c.boxes.contains_key("6"), "nothing is made before the home is off");
        while f.at() != Some(Step::Filling) {
            assert!(f.step());
        }
        assert_eq!(std::mem::take(&mut f.c.placing), [Placing { owner: hex::encode(A), name: "arriving.craft".into(), on: Some(cand(ATTIC).key) }]);
        assert_eq!(f.c.kept[ID].box_id, HOME);
        f.app();
        while f.c.kept[ID].box_id == HOME {
            assert!(f.c.placing.is_empty(), "its address stays while its home does");
            assert!(f.step());
        }
        let named: Vec<_> = std::mem::take(&mut f.c.placing).into_iter().map(|p| (p.name, p.on)).collect();
        assert_eq!(named, [("arriving.craft".into(), None), ("craft".into(), Some(cand(ATTIC).key))]);
        while f.step() {}
        assert!(f.boxes[&ATTIC].running && f.c.kept[ID].running);
        assert_eq!(f.boxes[&HOME].trash, Some(7), "the old box keeps its copy");
        // it stays its days, and goes when its owner's app has the new box's
        // backup
        f.now += LEFT_FOR - 1000;
        assert!(f.c.clear_left(&A, ID, f.now).unwrap_err().contains("30 days"));
        f.now += 2000;
        f.c.clear_left(&A, ID, f.now).unwrap();
        while f.step() {}
        assert!(f.boxes[&HOME].trash.is_none() && f.c.left.is_empty());
    }

    #[test]
    fn ended_after_any_step_it_is_at_home_and_starts_again() {
        for n in 0..length() {
            let mut f = Fleet::new();
            f.go();
            for _ in 0..n {
                f.onward();
            }
            if f.at().is_none() {
                assert_eq!(f.c.kept[ID].box_id, ATTIC);
                assert!(f.c.stay(&A, ID, f.now).is_err(), "it has moved");
                continue;
            }
            f.c.stay(&A, ID, f.now).unwrap();
            f.holds_true();
            // asked at once, before any box heard of the end
            f.c.change_game(&A, "alice", ID, "start", None, &[cand(HOME), cand(ATTIC)], &Policy::default(), f.now).unwrap();
            while f.step() {}
            assert!(f.boxes[&HOME].running && f.c.kept[ID].running, "after {n}: {:?}", f.boxes);
            assert_eq!(f.boxes[&ATTIC].world, None, "nothing stays on the other");
            assert!(f.c.left.is_empty() && !f.c.kept[ID].staying);
        }
    }

    #[test]
    fn a_box_gone_after_any_step_leaves_it_whole() {
        for gone in [HOME, ATTIC] {
            for n in 0..length() {
                let mut f = Fleet::new();
                f.go();
                for _ in 0..n {
                    f.onward();
                }
                f.away = vec![gone];
                while f.onward() {}
                f.holds_true();
                // it stays away past every order's life
                f.now += 2 * crate::compute::WAIT;
                f.c.forget(f.now);
                while f.onward() {}
                f.holds_true();
                assert!(f.at().is_none(), "{gone} gone after {n}: over by itself, {:?}", f.at());
                // back, it does not start what is not its own
                f.away.clear();
                f.now += 2 * RETRY;
                while f.step() {}
                f.holds_true();
                let home = f.c.kept[ID].box_id;
                let other = if home == HOME { ATTIC } else { HOME };
                assert!(!f.boxes[&other].running && f.boxes[&other].world.is_none(), "{gone} back after {n}: {:?}", f.boxes);
            }
        }
    }

    #[test]
    fn a_box_that_refuses_ends_it_at_home() {
        for refused in ["leave", "create", "start"] {
            let mut f = Fleet::new();
            f.go();
            loop {
                f.c.settle_moves(f.now);
                let (id, w) = f.c.boxes.iter().find_map(|(b, o)| Some((b.parse::<u64>().unwrap(), o.waiting.first()?.clone()))).unwrap();
                if serde_json::from_str::<serde_json::Value>(&w.order).unwrap()["do"] == refused {
                    f.c.outcomes(id, &[Done { seq: w.seq, error: Some("no room\n".into()), unknown: false }]).unwrap();
                    break;
                }
                f.step();
            }
            while f.step() {}
            let k = &f.c.kept[ID];
            assert_eq!((k.moving.is_none(), k.box_id, k.move_failed.as_str(), k.staying), (true, HOME, "no room", false), "{refused}");
            assert!(f.boxes[&ATTIC].world.is_none() && !f.boxes[&HOME].off);
        }
        // one that did not get the whole world says so, and may be given it
        // again
        let mut f = Fleet::new();
        f.go();
        while f.at() != Some(Step::Filling) {
            f.step();
        }
        f.c.check_move(&A, ID, f.now).unwrap();
        while f.step() {}
        assert_eq!((f.at(), f.c.kept[ID].move_failed.as_str()), (Some(Step::Filling), "the world has not come whole"));
        while f.onward() {}
        assert_eq!(f.c.kept[ID].box_id, ATTIC);
    }

    #[test]
    fn nothing_else_is_done_to_it_meanwhile() {
        let mut f = Fleet::new();
        f.go();
        let (p, boxes) = (Policy::default(), [cand(HOME), cand(ATTIC)]);
        for what in ["start", "stop", "restart", "delete", "purge"] {
            assert!(f.c.change_game(&A, "alice", ID, what, None, &boxes, &p, f.now).unwrap_err().contains("moving"), "{what}");
        }
        assert!(f.c.change_game(&A, "alice", ID, "resize", Some((1000, 4 * GIB, 16 * GIB)), &boxes, &p, f.now).is_err());
        assert!(f.c.move_game(&A, "alice", ID, &[SSH.into()], &boxes, &p, f.now).is_err());
        assert!(f.c.check_move(&A, ID, f.now).is_err(), "nothing to check yet");
        assert!(f.c.stay(&[2; 32], ID, f.now).is_err(), "only its owner");
    }

    #[test]
    fn where_it_may_move() {
        let f = Fleet::new();
        let p = Policy::default();
        let no = |boxes: &[Candidate]| f.c.move_to(ID, boxes, &p).map(|b| b.id).unwrap_err();
        assert_eq!(f.c.move_to(ID, &[cand(HOME), cand(ATTIC)], &p).unwrap().id, ATTIC);
        let off = Candidate { active: false, ..cand(HOME) };
        assert!(no(&[off, cand(ATTIC)]).contains("cannot be reached"));
        assert!(no(&[cand(HOME)]).contains("no other box"));
        let old = |id| Candidate { capabilities: cand(id).capabilities.into_iter().filter(|c| c != CAPABILITY).collect(), ..cand(id) };
        assert!(no(&[old(HOME), cand(ATTIC)]).contains("update"));
        assert!(no(&[cand(HOME), old(ATTIC)]).contains("no other box"));
        let full = Candidate { capabilities: ["compute", CAPABILITY, "compute-cpu:1000", "compute-memory:1024"].map(String::from).into(), ..cand(ATTIC) };
        assert!(no(&[cand(HOME), full]).contains("needs 2 GB"));
    }

    // there is a way back: a controller from before moves opens the state at
    // every step, and forgets the move. The world stays at home, and this
    // controller, back again, lets the server start there
    #[test]
    fn a_controller_from_before_moves_ran_in_between() {
        for cut in 0..=length() {
            let mut f = Fleet::new();
            f.go();
            for _ in 0..cut {
                f.onward();
            }
            let v = serde_json::to_value(&f.c).unwrap();
            // what it does not pass over: a server's fields
            for word in ["moving", "staying", "moveFailed", "move_failed"] {
                assert!(v["kept"][ID].get(word).is_none(), "{word}");
            }
            assert_eq!(serde_json::to_value(serde_json::from_value::<Computers>(v.clone()).unwrap()).unwrap(), v);
            let mut old = v;
            for gone in ["moves", "left"] {
                old.as_object_mut().unwrap().remove(gone);
            }
            f.c = serde_json::from_value(old).unwrap();
            for _ in 0..2 {
                f.now += 10;
                f.c.change_game(&A, "alice", ID, "start", None, &[cand(HOME), cand(ATTIC)], &Policy::default(), f.now).unwrap();
                while f.step() {}
            }
            let home = f.c.kept[ID].box_id;
            assert!(f.boxes[&home].running && f.c.kept[ID].running, "after {cut}: {:?}", f.boxes);
        }
    }

    // the moves share a record with the rest of the state: none begins that
    // could make it too large to write
    #[test]
    fn moves_never_outgrow_their_record() {
        let mut f = Fleet::new();
        let l = Left { server: "f".repeat(16), owner: "a".repeat(64), box_id: 9, box_key: "b".repeat(64), fate: Fate::Trash, since: 100, trashed: true, started: true, asked: 0 };
        for i in 0..400 {
            f.c.left.insert(format!("{i:016x}/9"), l.clone());
        }
        let e = f.c.move_game(&A, "alice", ID, &[SSH.into()], &[cand(HOME), cand(ATTIC)], &Policy::default(), f.now).unwrap_err();
        assert!(e.contains("too many servers move"), "{e}");
        assert!(f.c.kept[ID].running);
    }

    // what a moved server left on its old box goes with the server, and with
    // its owner's account
    #[test]
    fn what_it_left_goes_with_it() {
        for banned in [false, true] {
            let mut f = Fleet::new();
            f.go();
            while f.onward() {}
            assert_eq!(f.boxes[&HOME].trash, Some(7));
            if banned {
                f.c.purge_banned(&A, f.now);
            } else {
                let (p, boxes) = (Policy::default(), [cand(HOME), cand(ATTIC)]);
                // one that is not in Trash is not purged, nor its old copy
                assert!(f.c.change_game(&A, "alice", ID, "purge", None, &boxes, &p, f.now).unwrap_err().contains("not in Trash"));
                assert!(f.c.left.values().all(|l| l.fate == Fate::Trash) && !f.c.left.is_empty());
                f.c.change_game(&A, "alice", ID, "delete", None, &boxes, &p, f.now).unwrap();
                f.c.change_game(&A, "alice", ID, "purge", None, &boxes, &p, f.now).unwrap();
            }
            // the old box takes its orders last, the server forgotten by then
            for id in [ATTIC, HOME] {
                while let Some(w) = f.c.boxes[&id.to_string()].waiting.first().cloned() {
                    let v = serde_json::from_str(&w.order).unwrap();
                    let error = f.does(id, &v).err();
                    f.c.outcomes(id, &[Done { seq: w.seq, error, unknown: false }]).unwrap();
                    f.c.forget(f.now);
                    f.c.settle_moves(f.now);
                }
            }
            assert!(f.c.kept.is_empty() && f.c.left.is_empty());
            assert!(f.boxes.values().all(|b| b.world.is_none() && b.trash.is_none()), "{:?}", f.boxes);
        }
    }
}
