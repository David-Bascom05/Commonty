//! What two devices wrote at once where only one of it can stand: a cell of a
//! table, a page's title. The merge engine takes the side with the most changes
//! behind it; `settle` puts the later one there. Every one written stays in the
//! document's history, where `writes` finds it. Of a column, each thing it says is
//! joined by itself, and its options one by one.

use super::*;
use serde_json::Value as Json;

/// One value written into a cell or a title
#[derive(Clone, Debug, PartialEq)]
pub struct Write {
    pub peer: u64,
    pub counter: i32,
    /// seconds
    pub at: i64,
    /// the row, or the page's place in the sidebar
    pub of: String,
    /// the column, or "title"
    pub key: String,
    pub value: Json,
    /// another written at the same time took its place
    pub lost: bool,
}

/// Who wrote something, and when (seconds)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamp {
    pub peer: u64,
    pub at: i64,
}

struct Op {
    write: Write,
    lamport: u64,
    seen: VersionVector,
}

// for each row or page and what is written there, the writes
type Written<T> = BTreeMap<(String, String), Vec<T>>;

impl Op {
    fn before(&self, other: &Op) -> bool { (self.write.peer, self.write.counter) != (other.write.peer, other.write.counter) && other.seen.get(&self.write.peer).copied().unwrap_or(0) > self.write.counter }
    fn beside(&self, other: &Op) -> bool { !self.before(other) && !other.before(self) }
}

const COLUMNS: &str = "cid:root-schema:Map";

// `was` as two have changed it, `late` after `early`: what only one changed is as that
// one has it; lists and what is named in an object are joined part by part
fn joined(was: &Json, early: &Json, late: &Json) -> Json {
    if early == was || early == late { return late.clone(); }
    if late == was { return early.clone(); }
    let none = Default::default();
    match (early, late) {
        (Json::Object(e), Json::Object(l)) => {
            let w = was.as_object().unwrap_or(&none);
            let keys: std::collections::BTreeSet<&String> = w.keys().chain(e.keys()).chain(l.keys()).collect();
            let of = |m: &serde_json::Map<String, Json>, k: &String| m.get(k).cloned().unwrap_or(Json::Null);
            Json::Object(keys.into_iter().map(|k| (k.clone(), joined(&of(w, k), &of(e, k), &of(l, k)))).filter(|(_, v)| !v.is_null()).collect())
        }
        (Json::Array(e), Json::Array(l)) => {
            let w = was.as_array().map_or(&[][..], |w| w);
            let stays = l.iter().filter(|x| !w.contains(x) || e.contains(x));
            Json::Array(stays.chain(e.iter().filter(|x| !w.contains(x) && !l.contains(x))).cloned().collect())
        }
        _ => late.clone(),
    }
}

/// A value put into a map, and the peer whose change it was
#[derive(Clone, Debug, PartialEq)]
pub struct Put {
    pub peer: u64,
    pub map: String,
    pub key: String,
    pub value: serde_json::Value,
}

impl Doc {
    // the row or the page a map is of
    fn owner(&self, rows: &HashMap<String, String>, map: &str) -> Option<String> {
        if map == COLUMNS { return Some(String::new()); }
        if let Some(r) = rows.get(map) { return Some(r.clone()); }
        let node = map.strip_prefix("cid:")?.strip_suffix(":Map")?;
        self.pages_tree().contains(tree_id(node).ok()?).then(|| node.to_string())
    }

    // what was written into cells and titles from `from` on, oldest first for each place
    fn written(&self, from: &VersionVector, only: Option<&str>, many: bool) -> Result<Written<Op>, Error> {
        self.commit();
        let rows = self.doc.get_map("rows");
        let mut maps = HashMap::new();
        rows.for_each(|k, v| if let ValueOrContainer::Container(Container::Map(m)) = v { maps.insert(m.id().to_string(), k.to_string()); });
        let all = self.doc.export_json_updates_without_peer_compression(from, &self.doc.oplog_vv()).map_err(corrupt)?;
        let all = serde_json::to_value(&all).map_err(corrupt)?;
        let mut found: Written<(ID, i64, u64, Json)> = BTreeMap::new();
        for c in all["changes"].as_array().into_iter().flatten() {
            let Some((first, peer)) = c["id"].as_str().and_then(|i| i.split_once('@')) else { continue };
            let (Ok(first), Ok(peer)) = (first.parse::<i32>(), peer.parse::<u64>()) else { continue };
            for op in c["ops"].as_array().into_iter().flatten() {
                let (Some(map), Some(key), Some(n)) = (op["container"].as_str(), op["content"]["key"].as_str(), op["counter"].as_i64()) else { continue };
                if op["content"]["type"] != "insert" { continue; }
                let Some(of) = self.owner(&maps, map) else { continue };
                if only.is_some_and(|o| o != of) || (!maps.contains_key(map) && map != COLUMNS && key != "title") { continue; }
                let n = n as i32;
                found.entry((of, key.to_string())).or_default().push((ID::new(peer, n), c["timestamp"].as_i64().unwrap_or(0), c["lamport"].as_u64().unwrap_or(0) + (n - first) as u64, op["content"]["value"].clone()));
            }
        }
        // (one device's alone cannot have been written at once)
        if many { found.retain(|_, l| l.iter().any(|x| x.0.peer != l[0].0.peer)); }
        found.into_iter().map(|((of, key), l)| {
            let mut ops = l.into_iter().map(|(id, at, lamport, value)| {
                let seen = self.doc.frontiers_to_vv(&Frontiers::from(id)).ok_or(Error::Waiting)?;
                Ok(Op { write: Write { peer: id.peer, counter: id.counter, at, of: of.clone(), key: key.clone(), value, lost: false }, lamport, seen })
            }).collect::<Result<Vec<_>, Error>>()?;
            ops.sort_by_key(|o| (o.lamport, o.write.peer));
            Ok(((of, key), ops))
        }).collect()
    }

    /// After changes of other devices came in: where a cell or a title was written on two
    /// sides at once, the later one stands, and a column has what both did to it. A change of this device, so asked only where it
    /// may write. True when something was changed
    pub fn settle(&mut self) -> Result<bool, Error> {
        // (what is still to come may be what they follow)
        if self.waiting { return Ok(false); }
        let Some(before) = self.before.take() else { return Ok(false) };
        self.commit();
        // the changes on both sides start where the two were last the same
        let (now, mut from) = (self.doc.oplog_vv(), before.clone());
        for (peer, end) in now.iter() {
            let had = before.get(peer).copied().unwrap_or(0);
            if had >= *end { continue; }
            let knew = self.doc.frontiers_to_vv(&Frontiers::from(ID::new(*peer, had))).ok_or(Error::Waiting)?;
            for (p, n) in before.iter() {
                let least = knew.get(p).copied().unwrap_or(0).min(*n);
                if from.get(p).copied().unwrap_or(0) > least { from.set_end(ID::new(*p, least)); }
            }
        }
        let mut puts = vec![];
        for ((of, column), ops) in self.written(&from, None, true)? {
            let mut ends: Vec<&Op> = ops.iter().filter(|a| !ops.iter().any(|b| a.before(b))).collect();
            if of.is_empty() {
                // (one that was deleted stays so)
                let Some(stands) = self.schema().remove(&column).filter(|_| ends.len() > 1) else { continue };
                // what all of them started from
                let was = match ops.iter().rev().find(|a| ends.iter().all(|e| a.before(e))) {
                    Some(o) => o.write.value.clone(),
                    None => self.columns_at(&from)?.remove(&column).unwrap_or(Json::Null),
                };
                ends.sort_by_key(|o| (o.write.at, o.write.peer));
                let all = ends[1..].iter().fold(ends[0].write.value.clone(), |a, b| joined(&was, &a, &b.write.value));
                let last = ends[ends.len() - 1];
                if all != stands { puts.push(Write { value: all, ..last.write.clone() }); }
                continue;
            }
            // (the last stands now)
            let (Some(stands), Some(later)) = (ends.last(), ends.iter().max_by_key(|o| o.write.at)) else { continue };
            if later.write.at > stands.write.at && later.write.value != stands.write.value { puts.push(later.write.clone()); }
        }
        for w in &puts {
            self.put_write(w)?;
            // no later than the ones it follows: it is nobody's new edit
            self.doc.set_next_commit_timestamp(w.at);
            self.commit();
        }
        Ok(!puts.is_empty())
    }

    fn columns_at(&self, at: &VersionVector) -> Result<BTreeMap<String, Json>, Error> {
        let then = self.doc.fork_at(&self.doc.vv_to_frontiers(at)).map_err(corrupt)?;
        Ok(map_json(&then.get_map("schema").get_deep_value()))
    }

    fn put_write(&self, w: &Write) -> Result<(), Error> {
        if w.of.is_empty() { return self.doc.get_map("schema").insert(&w.key, json_to_loro(&w.value)).map_err(corrupt); }
        let m = match self.doc.get_map("rows").get(&w.of) {
            Some(ValueOrContainer::Container(Container::Map(m))) => m,
            _ => self.pages_tree().get_meta(tree_id(&w.of)?).map_err(corrupt)?,
        };
        m.insert(&w.key, json_to_loro(&w.value)).map_err(corrupt)
    }

    /// All that was written into a row's cells, or as a page's title, the newest first;
    /// without one, of all of them
    pub fn writes(&self, of: Option<&str>) -> Result<Vec<Write>, Error> {
        let from = self.doc.shallow_since_vv().to_vv();
        let mut out = vec![];
        for ((place, _), ops) in self.written(&from, of, false)? {
            if place.is_empty() { continue; }
            for (i, a) in ops.iter().enumerate() {
                // beside another, and what came after both (or stands) is the other's
                let lost = ops.iter().filter(|b| a.write.value != b.write.value && a.beside(b)).any(|b| {
                    ops[i + 1..].iter().find(|c| a.before(c) && b.before(c)).or_else(|| ops.last()).is_some_and(|c| c.write.value == b.write.value)
                });
                out.push((a.lamport, Write { lost, ..a.write.clone() }));
            }
        }
        out.sort_by_key(|(l, w)| std::cmp::Reverse((w.at, *l, w.peer)));
        Ok(out.into_iter().map(|(_, w)| w).collect())
    }

    /// For each row, when it was made and when something in it was written last, but for
    /// the columns `beside`. None for a row this copy has no history of
    pub fn stamps(&self, beside: &[String]) -> Result<BTreeMap<String, (Stamp, Stamp)>, Error> {
        const ROWS: &str = "cid:root-rows:Map";
        self.commit();
        let mut maps = HashMap::new();
        self.doc.get_map("rows").for_each(|k, v| if let ValueOrContainer::Container(Container::Map(m)) = v { maps.insert(m.id().to_string(), k.to_string()); });
        let all = self.doc.export_json_updates_without_peer_compression(&self.doc.shallow_since_vv().to_vv(), &self.doc.oplog_vv()).map_err(corrupt)?;
        let all = serde_json::to_value(&all).map_err(corrupt)?;
        let mut made: BTreeMap<String, Stamp> = BTreeMap::new();
        // (with what was written: `settle` puts a value there again at its own time, which is no new one)
        let mut last: BTreeMap<String, (i64, u64, u64)> = BTreeMap::new();
        for c in all["changes"].as_array().into_iter().flatten() {
            let Some(peer) = c["id"].as_str().and_then(|i| i.split_once('@')).and_then(|(_, p)| p.parse::<u64>().ok()) else { continue };
            let (at, lamport) = (c["timestamp"].as_i64().unwrap_or(0), c["lamport"].as_u64().unwrap_or(0));
            for op in c["ops"].as_array().into_iter().flatten() {
                let (Some(map), Some(key)) = (op["container"].as_str(), op["content"]["key"].as_str()) else { continue };
                let row = if map == ROWS { key } else if beside.iter().any(|b| b == key) { continue } else if let Some(r) = maps.get(map) { r } else { continue };
                if map == ROWS && made.get(row).is_none_or(|m| at < m.at) { made.insert(row.to_string(), Stamp { peer, at }); }
                // of two at one time the first stands for both
                let now = (at, u64::MAX - lamport, peer);
                if last.get(row).is_none_or(|l| now > *l) { last.insert(row.to_string(), now); }
            }
        }
        Ok(made.into_iter().filter_map(|(row, m)| { let l = last.get(&row)?; Some((row, (m, Stamp { peer: l.2, at: l.0 }))) }).collect())
    }

    /// Every value ever put into these maps, the oldest first, each with whose change it was: an
    /// update carries only its sender's own changes, whatever the value itself says
    pub fn puts(&self, maps: &[&str]) -> Result<Vec<Put>, Error> {
        self.commit();
        let all = self.doc.export_json_updates_without_peer_compression(&self.doc.shallow_since_vv().to_vv(), &self.doc.oplog_vv()).map_err(corrupt)?;
        let all = serde_json::to_value(&all).map_err(corrupt)?;
        let mut out = vec![];
        for c in all["changes"].as_array().into_iter().flatten() {
            let Some((from, peer)) = c["id"].as_str().and_then(|i| i.split_once('@')).and_then(|(n, p)| Some((n.parse::<i64>().ok()?, p.parse::<u64>().ok()?))) else { continue };
            for op in c["ops"].as_array().into_iter().flatten().filter(|op| op["content"]["type"] == "insert") {
                let (Some(key), Some(map)) = (op["content"]["key"].as_str(), maps.iter().find(|m| op["container"].as_str() == Some(&format!("cid:root-{m}:Map")))) else { continue };
                let at = c["lamport"].as_i64().unwrap_or(0) + op["counter"].as_i64().unwrap_or(from) - from;
                out.push(((at, peer), Put { peer, map: map.to_string(), key: key.into(), value: op["content"]["value"].clone() }));
            }
        }
        out.sort_by_key(|(at, _)| *at);
        Ok(out.into_iter().map(|(_, p)| p).collect())
    }

    /// One of them put back, as a new edit
    pub fn put_written(&mut self, of: &str, peer: u64, counter: i32) -> Result<Write, Error> {
        let w = self.writes(Some(of))?.into_iter().find(|w| w.peer == peer && w.counter == counter).ok_or_else(|| Error::Refused("nothing was written there then".into()))?;
        self.put_write(&w)?;
        self.commit();
        Ok(w)
    }
}
