//! The merge engine behind Pages (docs/design/pages.md, Merge engine): Loro,
//! pinned, and named nowhere else. One `Doc` is one page, database, sidebar,
//! comments or inbox document. Edits made here are this device's alone: what
//! `take` hands out carries only this device's own peer, so a receiver can
//! tie every change to the device that signed it (T5).

use commonty_pages_core::formula::Value;
use commonty_pages_core::update::{peer_id, DeviceKey, DocId, MAX_UPDATE};
use loro::{
    Container, ExportMode, Frontiers, IdSpan, ID, LoroDoc, LoroMap, LoroText, LoroTree, LoroValue, TreeID, TreeParentId, ContainerTrait,
    ValueOrContainer, VersionVector,
};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

mod both;
pub use both::{Put, Stamp, Write};
mod undo;
pub use undo::{Tracked, Undone, MAX_STEPS};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    TooLarge,
    Corrupt(String),
    NoSuchBlock,
    Refused(String),
    // an update whose earlier changes have not arrived
    Waiting,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

fn corrupt<E: std::fmt::Debug>(e: E) -> Error {
    Error::Corrupt(format!("{e:?}"))
}

// marks that grow when typing at their end; the rest stay put
pub const GROWING: &[&str] = &["bold", "italic", "underline", "strike", "color", "highlight"];
pub const FIXED: &[&str] = &["code", "link", "mention", "date", "pagelink", "pageline", "comment", "emoji"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub text: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub marks: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text: Vec<Span>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Block>,
}

/// A page that was deleted: when (seconds), and how many pages were in it
#[derive(Clone, Debug)]
pub struct Gone {
    pub page: String,
    pub title: String,
    pub icon: String,
    pub own: String,
    pub kind: String,
    pub at: i64,
    pub inside: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageNode {
    pub id: String,
    pub page: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// The picture shown for the icon: one of the person's own emoji
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub own: String,
    /// How the page looks (`LOOK`), only what is not as usual
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub look: BTreeMap<String, String>,
    /// A template for the rows of the table it stands in: `FORM`, and under `CELL` and a
    /// column's id what a new row has there
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub form: BTreeMap<String, String>,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<PageNode>,
}

// what a receiver reads from an update before it decides (update::check)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inspect {
    pub peers: Vec<u64>,
    pub changes: u32,
}

/// Up to where changes go, for each device that made them
pub fn ends(bytes: &[u8]) -> Result<Vec<u8>, Error> {
    Ok(LoroDoc::decode_import_blob_meta(bytes, true).map_err(corrupt)?.partial_end_vv.encode())
}

/// Which of a device's changes in a document an update has: from this count to that
pub fn span_of(bytes: &[u8], id: &DocId, device: &DeviceKey) -> Result<(i32, i32), Error> {
    let m = LoroDoc::decode_import_blob_meta(bytes, true).map_err(corrupt)?;
    let (peer, at) = (peer_id(device, id), |v: &VersionVector, p| v.get(&p).copied().unwrap_or(0));
    Ok((at(&m.partial_start_vv, peer), at(&m.partial_end_vv, peer)))
}

pub fn inspect(bytes: &[u8]) -> Result<Inspect, Error> {
    if bytes.len() > MAX_UPDATE {
        return Err(Error::TooLarge);
    }
    let m = LoroDoc::decode_import_blob_meta(bytes, true).map_err(corrupt)?;
    let mut peers: Vec<u64> = m
        .partial_end_vv
        .iter()
        .filter(|(p, end)| m.partial_start_vv.get(p).map_or(**end > 0, |s| s < *end))
        .map(|(p, _)| *p)
        .collect();
    peers.sort();
    Ok(Inspect { peers, changes: m.change_num })
}

/// Which of `peer`'s changes an update carries: the first, and the one after
/// the last; None when it carries none
pub fn range_of(bytes: &[u8], peer: u64) -> Option<(i32, i32)> {
    let m = LoroDoc::decode_import_blob_meta(bytes, true).ok()?;
    let end = *m.partial_end_vv.get(&peer)?;
    let start = m.partial_start_vv.get(&peer).copied().unwrap_or(0);
    (start < end).then_some((start, end))
}

/// One change made to a document, by whom and when: a place in its history
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub peer: u64,
    pub counter: i32,
    // seconds since 1970, as the device that made it said
    pub at: i64,
}

pub struct Doc {
    doc: LoroDoc,
    id: DocId,
    peer: u64,
    // this device's own counter already handed out by `take`
    taken: i32,
    steps: undo::Steps,
    waiting: bool,
    // where it stood before others' changes came in, until `settle`
    before: Option<VersionVector>,
    rows_made: RefCell<RowsMade>,
}

/// Every row a table was ever given, with the place of its cells, read off the
/// changes up to a version: None where they are cut off
#[derive(Default)]
struct RowsMade {
    upto: VersionVector,
    rows: BTreeMap<String, ((u32, u64), Option<loro::ContainerID>)>,
}

fn new_loro(peer: u64) -> Result<LoroDoc, Error> {
    settled(LoroDoc::new(), peer)
}

fn settled(d: LoroDoc, peer: u64) -> Result<LoroDoc, Error> {
    d.set_peer_id(peer).map_err(corrupt)?;
    let mut styles = loro::StyleConfigMap::new();
    for k in GROWING {
        styles.insert((*k).into(), loro::StyleConfig::new().expand(loro::ExpandType::After));
    }
    for k in FIXED {
        styles.insert((*k).into(), loro::StyleConfig::new().expand(loro::ExpandType::None));
    }
    d.config_text_style(styles);
    d.set_record_timestamp(true);
    // every commit a change of its own, so history has a place for each edit
    d.set_change_merge_interval(-1);
    Ok(d)
}

impl Doc {
    pub fn new(id: DocId, device: &DeviceKey) -> Result<Doc, Error> {
        let peer = peer_id(device, &id);
        let doc = new_loro(peer)?;
        Ok(Doc { doc, id, peer, taken: 0, steps: Default::default(), waiting: false, before: None, rows_made: Default::default() })
    }

    pub fn load(id: DocId, device: &DeviceKey, snapshot: &[u8]) -> Result<Doc, Error> {
        let mut d = Doc::new(id, device)?;
        d.import_own(snapshot)?;
        d.taken = d.own_counter();
        Ok(d)
    }

    /// The document as it is now, to go on editing there while this one takes
    /// in other devices' changes. Both are this device's: its edits are made
    /// in one of the two, and the other takes them (`follow`) before it makes
    /// any. Costs as much as the document is large
    pub fn branch(&self) -> Result<Doc, Error> {
        self.commit();
        let doc = settled(self.doc.fork(), self.peer)?;
        Ok(Doc { doc, id: self.id, peer: self.peer, taken: self.taken, steps: Default::default(), waiting: false, before: None, rows_made: Default::default() })
    }

    /// Takes this device's own changes from the other of the two. Whether both
    /// have the same ones now: not so when they build on changes not here
    pub fn follow(&mut self, other: &Doc) -> Result<bool, Error> {
        if let Some((_, bytes)) = other.peek_since(self.own_counter())? { self.import_own(&bytes)?; }
        Ok(self.own_counter() == other.own_counter())
    }

    pub fn id(&self) -> DocId {
        self.id
    }
    pub fn peer(&self) -> u64 {
        self.peer
    }

    /// How many changes this device has made in the document, so far
    pub fn own_counter(&self) -> i32 {
        self.doc.oplog_vv().get(&self.peer).copied().unwrap_or(0)
    }

    /// How many changes of a device's are here
    pub fn counter_of(&self, device: &DeviceKey) -> i32 {
        self.doc.oplog_vv().get(&peer_id(device, &self.id)).copied().unwrap_or(0)
    }

    fn commit(&self) {
        self.doc.commit();
    }

    // this device's edits not yet handed out, as one update with only its
    // own peer in it; None when there are none
    pub fn take(&mut self) -> Result<Option<Vec<u8>>, Error> {
        self.commit();
        let now = self.own_counter();
        if now <= self.taken {
            return Ok(None);
        }
        let span = IdSpan::new(self.peer, self.taken, now);
        let bytes = self.doc.export(ExportMode::updates_in_range(vec![span])).map_err(corrupt)?;
        self.taken = now;
        Ok(Some(bytes))
    }

    /// This device's changes from number `from` on, as one update, without
    /// handing them out: the end of the range with the bytes, None when there
    /// are none. A flush that failed asks again for the same range, and
    /// several edits typed between two flushes go as one object
    pub fn peek_since(&self, from: i32) -> Result<Option<(i32, Vec<u8>)>, Error> {
        self.commit();
        let now = self.own_counter();
        if now <= from { return Ok(None); }
        Ok(Some((now, self.changes(self.peer, from.max(0), now)?)))
    }
    fn changes(&self, peer: u64, from: i32, to: i32) -> Result<Vec<u8>, Error> {
        self.doc.export(ExportMode::updates_in_range(vec![IdSpan::new(peer, from, to)])).map_err(corrupt)
    }

    /// As `peek_since`, but no more than one object may hold: the rest is
    /// asked for from where this one ends
    pub fn peek_some(&self, from: i32) -> Result<Option<(i32, Vec<u8>)>, Error> {
        self.some_from(self.peer, from)
    }

    /// The same of what another device wrote here
    pub fn some_of(&self, device: &DeviceKey, from: i32) -> Result<Option<(i32, Vec<u8>)>, Error> {
        self.some_from(peer_id(device, &self.id), from)
    }

    fn some_from(&self, peer: u64, from: i32) -> Result<Option<(i32, Vec<u8>)>, Error> {
        self.commit();
        let from = from.max(0);
        let mut to = self.doc.oplog_vv().get(&peer).copied().unwrap_or(0);
        if to <= from { return Ok(None); }
        let mut bytes = self.changes(peer, from, to)?;
        while bytes.len() > MAX_UPDATE {
            let n = (to - from) as u64;
            if n <= 1 { return Err(Error::TooLarge); }
            to = from + (n * MAX_UPDATE as u64 * 9 / 10 / bytes.len() as u64).clamp(1, n - 1) as i32;
            bytes = self.changes(peer, from, to)?;
        }
        Ok(Some((to, bytes)))
    }

    // takes another device's update; refused whole, with the document as it
    // was, when it does not parse (T6). Dependencies not yet here wait inside
    // the engine and are applied when they come (T10)
    pub fn import(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if bytes.len() > MAX_UPDATE {
            return Err(Error::TooLarge);
        }
        self.commit();
        let before = self.doc.oplog_vv();
        if !before.is_empty() { self.before.get_or_insert(before); }
        self.import_own(bytes)
    }

    /// What this device kept itself, of any size
    pub fn import_own(&mut self, bytes: &[u8]) -> Result<(), Error> {
        LoroDoc::decode_import_blob_meta(bytes, true).map_err(corrupt)?;
        let st = self.doc.import_with(bytes, "remote").map_err(corrupt)?;
        self.waiting = st.pending.is_some();
        Ok(())
    }

    // Whether an update would add pages, blocks of type page, or rows: asked
    // of a guest's update, on a copy, before the real import (T19). Two ways,
    // either enough: an operation that makes one (so a page made and deleted
    // in the same update still counts, as does moving a deleted page back),
    // and more of them alive after than before
    pub fn would_create(&self, bytes: &[u8]) -> Result<bool, Error> {
        if bytes.len() > MAX_UPDATE {
            return Err(Error::TooLarge);
        }
        let f = self.doc.fork();
        let alive_before = alive(&f);
        let deleted_before = deleted_nodes(&f);
        let before = f.oplog_vv();
        let st = f.import(bytes).map_err(corrupt)?;
        // changes it depends on are not here yet: nothing can be said until
        // they are, so the caller holds the update and asks again
        if st.pending.is_some() {
            return Err(Error::Waiting);
        }
        let after = f.oplog_vv();
        let ops = f.export_json_updates_without_peer_compression(&before, &after).map_err(corrupt)?;
        let ops = serde_json::to_value(&ops).map_err(corrupt)?;
        let by_ops = ops["changes"].as_array().into_iter().flatten().flat_map(|c| c["ops"].as_array().into_iter().flatten()).any(|op| {
            creates(op) || (op["content"]["type"] == "move" && op["content"]["target"].as_str().is_some_and(|t| deleted_before.contains(t)))
        });
        let alive_after = alive(&f);
        let grew = alive_after.iter().any(|x| !alive_before.contains(x));
        Ok(by_ops || grew)
    }

    // whether the last import left changes waiting for ones not yet here
    pub fn waiting(&self) -> bool {
        self.waiting
    }

    /// Whether every change an update carries is here already
    pub fn holds(&self, bytes: &[u8]) -> Result<bool, Error> {
        Ok(self.reaches(&ends(bytes)?))
    }

    /// The same, from what `ends` says of the changes
    pub fn reaches(&self, ends: &[u8]) -> bool {
        let here = self.doc.oplog_vv();
        VersionVector::decode(ends).is_ok_and(|e| e.iter().all(|(p, end)| here.get(p).is_some_and(|h| h >= end)))
    }

    pub fn version(&self) -> Vec<u8> {
        self.doc.oplog_vv().encode()
    }

    pub fn missing_since(&self, version: &[u8]) -> Result<Vec<u8>, Error> {
        let vv = VersionVector::decode(version).map_err(corrupt)?;
        self.doc.export(ExportMode::updates(&vv)).map_err(corrupt)
    }

    pub fn snapshot(&self) -> Result<Vec<u8>, Error> {
        self.commit();
        self.doc.export(ExportMode::Snapshot).map_err(corrupt)
    }

    // the state without history, for phones and for trimming old history
    pub fn shallow(&self) -> Result<Vec<u8>, Error> {
        self.commit();
        self.doc.export(ExportMode::shallow_snapshot(&self.doc.oplog_frontiers())).map_err(corrupt)
    }

    /// Its first history is not here: it came from a copy without it
    pub fn shortened(&self) -> bool {
        self.doc.is_shallow()
    }

    // a hash of the document's state, the same on every device that has the
    // same changes; what a snapshot's claim is checked against (T7)
    pub fn state_hash(&self) -> [u8; 32] {
        self.commit();
        let v = canonical(&self.doc.get_deep_value());
        blake3::derive_key("commonty pages state v1", serde_json::to_string(&v).unwrap().as_bytes())
    }

    pub fn json(&self) -> serde_json::Value {
        self.commit();
        canonical(&self.doc.get_deep_value())
    }

    /// Every change the document has, newest first
    pub fn history(&self) -> Result<Vec<Version>, Error> {
        self.commit();
        let tips: Vec<loro::ID> = self.doc.oplog_frontiers().iter().collect();
        let mut out = vec![];
        self.doc
            .travel_change_ancestors(&tips, &mut |c| {
                out.push((c.lamport, Version { peer: c.id.peer, counter: c.id.counter + c.len as i32 - 1, at: c.timestamp }));
                std::ops::ControlFlow::Continue(())
            })
            .map_err(corrupt)?;
        // (a time is in seconds: of two devices' changes in one, the one that knew of the other came after it)
        out.sort_by_key(|(lamport, v)| std::cmp::Reverse((v.at, *lamport, v.counter)));
        Ok(out.into_iter().map(|(_, v)| v).collect())
    }

    /// The last change, and when the first was made: read off the ends, not all between
    pub fn ends(&self) -> Option<(Version, i64)> {
        self.commit();
        let last = self.doc.oplog_frontiers().iter().filter_map(|i| self.doc.get_change(i).map(|c| (c.timestamp, c.lamport, i))).max_by_key(|(at, l, i)| (*at, *l, i.peer))?;
        let first = self.doc.oplog_vv().keys().filter_map(|peer| self.doc.get_change(loro::ID::new(*peer, 0))).map(|c| c.timestamp).min()?;
        Some((Version { peer: last.2.peer, counter: last.2.counter, at: last.0 }, first))
    }

    /// Of `all` (from `history`), the places right before several lines were taken
    /// out at once, or others written in their stead, as putting a version back
    /// does. Read off the changes themselves, so older ones are found too
    pub fn rewritten(&self, all: &[Version]) -> HashSet<(u64, i32)> {
        let mut by_peer: HashMap<u64, Vec<&Version>> = HashMap::new();
        for v in all { by_peer.entry(v.peer).or_default().push(v); }
        let does = |peer: u64, from: i32, to: i32, what: &str| {
            let ops = |c| serde_json::to_value(c).ok().and_then(|c| c["ops"].as_array().cloned()).unwrap_or_default();
            self.doc.export_json_in_id_span(IdSpan::new(peer, from, to)).into_iter().flat_map(ops)
                .any(|o| o["container"].as_str().is_some_and(|c| c.ends_with(":Tree")) && o["content"]["type"] == what)
        };
        let mut out = HashSet::new();
        for (peer, mut vs) in by_peer {
            vs.sort_by_key(|v| v.counter);
            // the place before the run of lines taken out, how many, and when the last went
            let mut run: Option<(i32, u32, i64)> = None;
            for w in vs.windows(2) {
                let (before, v) = (w[0], w[1]);
                // (a line taken out is one operation in a change of its own)
                if v.counter == before.counter + 1 && does(peer, v.counter, v.counter + 1, "delete") {
                    let (from, n, _) = run.unwrap_or((before.counter, 0, 0));
                    run = Some((from, n + 1, v.at));
                    continue;
                }
                let Some((from, n, at)) = run.take() else { continue };
                if n > 1 || (v.at - at <= 1 && does(peer, before.counter + 1, v.counter + 1, "create")) { out.insert((peer, from)); }
            }
            if let Some((from, 2.., _)) = run { out.insert((peer, from)); }
        }
        out
    }

    /// The page's blocks as they were after `v`
    pub fn blocks_at(&self, v: &Version) -> Result<Vec<Block>, Error> {
        self.commit();
        let past = self.doc.fork_at(&loro::Frontiers::from(loro::ID::new(v.peer, v.counter))).map_err(corrupt)?;
        let d = Doc { doc: past, id: self.id, peer: self.peer, taken: 0, steps: Default::default(), waiting: false, before: None, rows_made: Default::default() };
        Ok(d.blocks())
    }

    fn blocks_tree(&self) -> LoroTree {
        let t = self.doc.get_tree("blocks");
        t.enable_fractional_index(0);
        t
    }

    pub fn add_block(&mut self, parent: Option<&str>, index: usize, kind: &str) -> Result<String, Error> {
        let t = self.blocks_tree();
        let p = parent_of(parent)?;
        let n = t.children_num(p).unwrap_or(0);
        let id = t.create_at(p, index.min(n)).map_err(corrupt)?;
        let meta = t.get_meta(id).map_err(corrupt)?;
        meta.insert("type", kind).map_err(corrupt)?;
        meta.insert_container("text", LoroText::new()).map_err(corrupt)?;
        self.commit();
        self.did_add(&id.to_string());
        Ok(id.to_string())
    }

    /// A new block that is what it is by a property: the two are one edit to
    /// take back, and where the block stays for others' words, the property does
    pub fn add_block_with(&mut self, parent: Option<&str>, index: usize, kind: &str, key: &str, value: &serde_json::Value) -> Result<String, Error> {
        let id = self.add_block(parent, index, kind)?;
        let on = self.steps.pause();
        let set = self.set_block_prop(&id, key, value);
        self.steps.resume(on);
        set.map(|()| id)
    }

    pub fn move_block(&mut self, id: &str, parent: Option<&str>, index: usize) -> Result<(), Error> {
        let t = self.blocks_tree();
        let name = id;
        let id = tree_id(id)?;
        let p = parent_of(parent)?;
        let n = t.children_num(p).unwrap_or(0);
        let same = t.parent(id) == Some(p);
        let max = if same { n.saturating_sub(1) } else { n };
        let was = undo::stands(&t, id);
        t.mov_to(id, p, index.min(max)).map_err(|e| Error::Refused(format!("{e:?}")))?;
        self.commit();
        self.did_move(name, was);
        Ok(())
    }

    pub fn delete_block(&mut self, id: &str) -> Result<(), Error> {
        self.did_delete(id);
        self.blocks_tree().delete(tree_id(id)?).map_err(corrupt)?;
        self.commit();
        Ok(())
    }

    /// A block deleted (or joined to another) on one device while another wrote
    /// in it: what no deletion had seen comes back, in that block, where it was.
    /// Worked out from the document alone, so whoever has both sides makes the
    /// same of it, whenever that is: it is the same block, and the letters a
    /// deletion had seen go from it. Whether anything was changed
    pub fn give_back(&mut self) -> Result<bool, Error> {
        self.commit();
        let t = self.blocks_tree();
        let own = self.own_counter();
        let mut past: Option<(ID, LoroDoc)> = None;
        for n in t.nodes() {
            let gone = t.is_node_deleted(&n).unwrap_or(false);
            // what was deleted: the block, or one it is in
            let mut top = n;
            while let (true, Some(TreeParentId::Node(p))) = (gone, t.parent(top)) { top = p; }
            let Some(last) = t.get_last_move_id(&top) else { continue };
            let meta = t.get_meta(n).map_err(corrupt)?;
            let Some(ValueOrContainer::Container(Container::Text(text))) = meta.get("text") else { continue };
            // one there again matters only when a deletion crossed with its coming back
            if !gone && meta.get("back").is_none() { continue; }
            let letters: Vec<Option<ID>> = (0..text.len_unicode()).map(|i| text.get_cursor(i, Default::default()).and_then(|c| c.id)).collect();
            // the letters a deletion had seen; whoever brought the block back had seen more
            // (a shortened copy may not say: a device with the whole history does)
            let Ok(at) = self.at(last) else { continue };
            let mut seen = if gone { at.clone() } else { VersionVector::default() };
            let unseen = |seen: &VersionVector| letters.iter().any(|l| l.is_some_and(|l| !seen.includes_id(l)));
            if gone && !unseen(&seen) { continue; }
            let crossed = self.deletions(top, &at)?;
            if !gone && crossed.is_empty() { continue; }
            for d in crossed { seen.merge(&self.at(d)?); }
            if !unseen(&seen) {
                if !gone { t.delete(n).map_err(corrupt)?; }
                continue;
            }
            if gone {
                if past.as_ref().is_none_or(|p| p.0 != last) { past = self.before(last).map(|d| (last, d)); }
                let (parent, i) = past.as_ref().map_or((TreeParentId::Root, usize::MAX), |(_, d)| stood(&d.get_tree("blocks"), &t, top));
                self.undelete("blocks", n)?;
                let max = t.children_num(parent).unwrap_or(0) - (t.parent(n) == Some(parent)) as usize;
                t.mov_to(n, parent, i.min(max)).map_err(corrupt)?;
                meta.insert("back", true).map_err(corrupt)?;
            }
            for i in (0..letters.len()).rev().filter(|&i| letters[i].is_some_and(|l| seen.includes_id(l))) { text.delete(i, 1).map_err(corrupt)?; }
            self.commit();
        }
        self.commit();
        Ok(self.own_counter() > own)
    }

    /// The place right behind a block, or where it was if it is gone, and the
    /// text it has; None for one that was never here
    pub fn behind(&self, id: &str) -> Option<(Option<String>, usize, String)> {
        let (t, n) = (self.blocks_tree(), tree_id(id).ok()?);
        if !t.contains(n) { return None; }
        let text = match t.get_meta(n).ok()?.get("text") { Some(ValueOrContainer::Container(Container::Text(x))) => x.to_string(), _ => String::new() };
        let (parent, i) = if t.is_node_deleted(&n).unwrap_or(true) {
            let past = t.get_last_move_id(&n).and_then(|last| self.before(last));
            past.map_or((TreeParentId::Root, usize::MAX), |d| stood(&d.get_tree("blocks"), &t, n))
        } else {
            let parent = t.parent(n)?;
            (parent, t.children(parent)?.iter().position(|k| *k == n)? + 1)
        };
        Some((if let TreeParentId::Node(p) = parent { Some(p.to_string()) } else { None }, i, text))
    }

    // what the device that made change `id` had seen, with it
    fn at(&self, id: ID) -> Result<VersionVector, Error> {
        self.doc.frontiers_to_vv(&Frontiers::from(id)).ok_or(Error::Corrupt("a change without its history".into()))
    }

    // the document right before change `id`; None when its history is cut off
    fn before(&self, id: ID) -> Option<LoroDoc> {
        let c = self.doc.get_change(id)?;
        let to = if id.counter > c.id.counter { Frontiers::from(ID::new(id.peer, id.counter - 1)) } else { c.deps };
        self.doc.fork_at(&to).ok()
    }

    // the deletions of a block that are not in `seen`
    fn deletions(&self, block: TreeID, seen: &VersionVector) -> Result<Vec<ID>, Error> {
        let ops = self.doc.export_json_updates_without_peer_compression(seen, &self.doc.oplog_vv()).map_err(corrupt)?;
        let ops = serde_json::to_value(&ops).map_err(corrupt)?;
        let mut out = vec![];
        for c in ops["changes"].as_array().into_iter().flatten() {
            let Some(peer) = c["id"].as_str().and_then(|i| i.split_once('@')?.1.parse().ok()) else { continue };
            for op in c["ops"].as_array().into_iter().flatten() {
                if op["content"]["type"] == "delete" && op["content"]["target"].as_str() == Some(&block.to_string()) {
                    out.extend(op["counter"].as_i64().map(|n| ID::new(peer, n as i32)));
                }
            }
        }
        Ok(out)
    }

    // The engine moves no deleted block, but takes such a move from others: so
    // it is written out as a change of this device and taken in
    fn undelete(&self, tree: &str, node: TreeID) -> Result<(), Error> {
        self.commit();
        let tips: Vec<ID> = self.doc.oplog_frontiers().iter().collect();
        let after = |i: &ID| self.doc.get_change(*i).map(|c| c.lamport + (i.counter - c.id.counter) as u32 + 1);
        // never a time before what it follows (the engine rounds up, and clocks differ)
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let now = tips.iter().filter_map(|i| Some(self.doc.get_change(*i)?.timestamp)).fold(now, i64::max);
        let n = self.own_counter();
        let change = serde_json::json!({ "schema_version": 1, "start_version": {}, "peers": null, "changes": [{
            "id": format!("{n}@{}", self.peer), "timestamp": now, "msg": null,
            "deps": tips.iter().map(|i| i.to_string()).collect::<Vec<_>>(), "lamport": tips.iter().filter_map(after).max().unwrap_or(0),
            "ops": [{ "container": format!("cid:root-{tree}:Tree"), "counter": n,
                "content": { "type": "move", "target": node.to_string(), "parent": null, "fractional_index": "80" } }] }] });
        self.doc.import_json_updates(change.to_string()).map_err(corrupt)?;
        Ok(())
    }

    pub fn set_block_type(&mut self, id: &str, kind: &str) -> Result<(), Error> {
        let meta = self.block_meta(id)?;
        let was = meta_str(&meta, "type");
        meta.insert("type", kind).map_err(corrupt)?;
        self.commit();
        self.did_kind(id, was, kind);
        Ok(())
    }

    pub fn set_block_prop(&mut self, id: &str, key: &str, value: &serde_json::Value) -> Result<(), Error> {
        let meta = self.block_meta(id)?;
        let props = match meta.get("props") {
            Some(ValueOrContainer::Container(Container::Map(m))) => m,
            _ => meta.insert_container("props", LoroMap::new()).map_err(corrupt)?,
        };
        let was = props.get(key).map_or(serde_json::Value::Null, |v| loro_json(&v.get_deep_value()));
        props.insert(key, json_to_loro(value)).map_err(corrupt)?;
        self.commit();
        self.did_prop(id, key, was, value);
        Ok(())
    }

    fn block_meta(&self, id: &str) -> Result<LoroMap, Error> {
        let t = self.blocks_tree();
        let id = tree_id(id)?;
        if !t.contains(id) || t.is_node_deleted(&id).unwrap_or(true) {
            return Err(Error::NoSuchBlock);
        }
        t.get_meta(id).map_err(corrupt)
    }

    // for a change of it: one that is missing is made
    fn block_text(&self, id: &str) -> Result<LoroText, Error> {
        match self.text_there(id) {
            Some(t) => Ok(t),
            None => self.block_meta(id)?.insert_container("text", LoroText::new()).map_err(corrupt),
        }
    }
    fn text_there(&self, id: &str) -> Option<LoroText> {
        match self.block_meta(id).ok()?.get("text") { Some(ValueOrContainer::Container(Container::Text(t))) => Some(t), _ => None }
    }

    /// Where a place in a block's text as `was` has it (in UTF-16 units) is
    /// here. It keeps to the letter before it, or with `ahead` to the one behind
    /// it; to where that was when it is gone. None when that cannot be said
    pub fn place(&self, was: &Doc, id: &str, at: usize, ahead: bool) -> Option<usize> {
        let (old, now) = (was.text_there(id)?, self.text_there(id)?);
        let mut units = 0;
        let letters = old.to_string().chars().take_while(|c| { units += c.len_utf16(); units <= at }).count();
        if letters == 0 && !ahead { return Some(0); }
        let c = old.get_cursor(letters - !ahead as usize, loro::cursor::Side::Middle)?;
        let found = self.doc.get_cursor_pos(&c).ok()?;
        let letters = found.current.pos + (!ahead && found.update.is_none()) as usize;
        Some(now.to_string().chars().take(letters).map(char::len_utf16).sum())
    }

    /// The lasting names of the first and the last letter of some words of a block
    /// (in UTF-16 units), for what is written elsewhere about them. None: no words
    pub fn hold(&self, id: &str, from: usize, to: usize) -> Option<(String, String)> {
        let t = self.text_there(id)?;
        let (mut units, mut first, mut last) = (0, None, None);
        for (i, c) in t.to_string().chars().enumerate() {
            if units >= from && units < to { first = first.or(Some(i)); last = Some(i); }
            units += c.len_utf16();
        }
        let name = |i: usize| t.get_cursor(i, loro::cursor::Side::Middle).and_then(|c| c.id).map(|id| id.to_string());
        Some((name(first?)?, name(last?)?))
    }

    /// Where the words are now that `hold` named (in UTF-16 units). None: they are gone, or
    /// those are no names of letters of this block
    pub fn held(&self, id: &str, first: &str, last: &str) -> Option<(usize, usize)> {
        let t = self.text_there(id)?;
        let place = |name: &str| {
            let c = loro::cursor::Cursor::new(Some(self.steps.letter(loro::ID::try_from(name).ok()?)), t.id(), loro::cursor::Side::Middle, 0);
            self.doc.get_cursor_pos(&c).ok().map(|p| (p.current.pos, p.update.is_none()))
        };
        let (from, (last, there)) = (place(first)?.0, place(last)?);
        let to = last + there as usize;
        let now = t.to_string();
        let units = |n: usize| now.chars().take(n).map(char::len_utf16).sum();
        (from < to).then(|| (units(from), units(to)))
    }

    // positions in UTF-16 units, as the window counts them
    pub fn splice(&mut self, id: &str, pos: usize, delete: usize, insert: &str) -> Result<(), Error> {
        let t = self.block_text(id)?;
        let len = t.len_utf16();
        let pos = pos.min(len);
        let delete = delete.min(len - pos);
        self.did_splice(id, &t, pos, delete);
        t.splice_utf16(pos, delete, insert).map_err(corrupt)?;
        self.commit();
        self.did_write(id, &t, pos, insert);
        Ok(())
    }

    pub fn mark(&mut self, id: &str, start: usize, end: usize, key: &str, value: &serde_json::Value) -> Result<(), Error> {
        if !GROWING.contains(&key) && !FIXED.contains(&key) {
            return Err(Error::Refused(format!("unknown mark {key}")));
        }
        let t = self.block_text(id)?;
        let len = t.len_utf16();
        let (s, e) = (start.min(len), end.min(len));
        if s >= e {
            return Ok(());
        }
        self.did_mark(id, &t, s, e, key, value);
        if value.is_null() || value == &serde_json::Value::Bool(false) {
            t.unmark_utf16(s..e, key).map_err(corrupt)?;
        } else {
            t.mark_utf16(s..e, key, json_to_loro(value)).map_err(corrupt)?;
        }
        self.commit();
        Ok(())
    }

    pub fn blocks(&self) -> Vec<Block> {
        self.commit();
        let t = self.blocks_tree();
        children_blocks(&t, TreeParentId::Root)
    }

    pub fn block_count(&self) -> usize {
        let t = self.blocks_tree();
        t.nodes().into_iter().filter(|n| !t.is_node_deleted(n).unwrap_or(true)).count()
    }

    // ----- the sidebar: a tree of pages -----

    fn pages_tree(&self) -> LoroTree {
        let t = self.doc.get_tree("pages");
        t.enable_fractional_index(0);
        t
    }

    pub fn add_page(&mut self, parent: Option<&str>, index: usize, page: &str, title: &str, kind: &str) -> Result<String, Error> {
        let t = self.pages_tree();
        let p = parent_of(parent)?;
        let n = t.children_num(p).unwrap_or(0);
        let id = t.create_at(p, index.min(n)).map_err(corrupt)?;
        let meta = t.get_meta(id).map_err(corrupt)?;
        meta.insert("page", page).map_err(corrupt)?;
        meta.insert("title", title).map_err(corrupt)?;
        meta.insert("kind", kind).map_err(corrupt)?;
        self.commit();
        Ok(id.to_string())
    }

    pub fn move_page(&mut self, id: &str, parent: Option<&str>, index: usize) -> Result<(), Error> {
        let t = self.pages_tree();
        let id = tree_id(id)?;
        let p = parent_of(parent)?;
        let n = t.children_num(p).unwrap_or(0);
        let max = if t.parent(id) == Some(p) { n.saturating_sub(1) } else { n };
        t.mov_to(id, p, index.min(max)).map_err(|e| Error::Refused(format!("{e:?}")))?;
        self.commit();
        Ok(())
    }

    /// `own`: the picture for the icon, beside the icon the page has. An app that does
    /// not know it shows that one; once another icon is chosen there, that one holds
    pub fn set_page(&mut self, id: &str, key: &str, value: &str) -> Result<(), Error> {
        if !["title", "icon", "own"].contains(&key) && !LOOK.contains(&key) && !of_form(key) {
            return Err(Error::Refused(key.into()));
        }
        let m = self.pages_tree().get_meta(tree_id(id)?).map_err(corrupt)?;
        let value = if key == "own" && !value.is_empty() { serde_json::json!([value, meta_str(&m, "icon")]).to_string() } else { value.into() };
        m.insert(key, value).map_err(corrupt)?;
        self.commit();
        Ok(())
    }

    /// The pages the person marked with a star, in their order: any page they have, also one
    /// that stands in another sidebar
    pub fn starred(&self) -> Vec<String> {
        self.commit();
        let LoroValue::Map(m) = self.doc.get_map(STARRED).get_value() else { return vec![] };
        let mut all: Vec<(f64, String)> = m.iter().filter_map(|(k, v)| match v { LoroValue::Double(n) if n.is_finite() => Some((*n, k.clone())), _ => None }).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        all.into_iter().map(|(_, k)| k).collect()
    }

    /// Marks a page, before another marked one or at the end; `on` false takes the star away
    pub fn star(&mut self, page: &str, on: bool, before: Option<&str>) -> Result<(), Error> {
        let m = self.doc.get_map(STARRED);
        if !on { m.delete(page).map_err(corrupt)?; self.commit(); return Ok(()); }
        let all: Vec<String> = self.starred().into_iter().filter(|p| p != page).collect();
        let i = before.and_then(|b| all.iter().position(|p| p == b)).unwrap_or(all.len());
        let at = |i: usize| match m.get(&all[i]) { Some(ValueOrContainer::Value(LoroValue::Double(n))) => n, _ => 0.0 };
        let new = match (i > 0, i < all.len()) {
            (false, false) => 0.0,
            (true, false) => at(i - 1) + 1.0,
            (false, true) => at(0) - 1.0,
            (true, true) => (at(i - 1) + at(i)) / 2.0,
        };
        m.insert(page, new).map_err(corrupt)?;
        self.commit();
        Ok(())
    }

    pub fn delete_page(&mut self, id: &str) -> Result<(), Error> {
        self.pages_tree().delete(tree_id(id)?).map_err(corrupt)?;
        self.commit();
        Ok(())
    }

    /// The pages that were deleted themselves, each with how many go with it
    pub fn deleted_pages(&self) -> Vec<Gone> {
        self.commit();
        let t = self.pages_tree();
        let mut out: BTreeMap<TreeID, Gone> = BTreeMap::new();
        for n in t.nodes() {
            if !t.is_node_deleted(&n).unwrap_or(false) { continue; }
            let mut top = n;
            while let Some(TreeParentId::Node(p)) = t.parent(top) { top = p; }
            let Ok(m) = t.get_meta(top) else { continue };
            let at = || t.get_last_move_id(&top).and_then(|i| self.doc.get_change(i)).map_or(0, |c| c.timestamp);
            let g = out.entry(top).or_insert_with(|| Gone { page: meta_str(&m, "page"), title: meta_str(&m, "title"), icon: meta_str(&m, "icon"), own: own_icon(&m), kind: meta_str(&m, "kind"), at: at(), inside: 0 });
            if top != n { g.inside += 1; }
        }
        out.into_values().collect()
    }

    /// A deleted page where it stood, with all that is in it; at the top level
    /// when the page it stood in is not there
    pub fn put_back(&mut self, page: &str) -> Result<(), Error> {
        self.commit();
        let t = self.pages_tree();
        let gone = |n: &TreeID| t.is_node_deleted(n).unwrap_or(false) && !matches!(t.parent(*n), Some(TreeParentId::Node(_)));
        let n = t.nodes().into_iter().find(|n| gone(n) && t.get_meta(*n).is_ok_and(|m| meta_str(&m, "page") == page)).ok_or(Error::NoSuchBlock)?;
        let (parent, i) = t.get_last_move_id(&n).and_then(|i| self.before(i)).map_or((TreeParentId::Root, usize::MAX), |d| stood(&d.get_tree("pages"), &t, n));
        self.undelete("pages", n)?;
        let max = t.children_num(parent).unwrap_or(0) - (t.parent(n) == Some(parent)) as usize;
        t.mov_to(n, parent, i.min(max)).map_err(corrupt)?;
        self.commit();
        Ok(())
    }

    /// Every page this document has named, deleted ones too, and its kind
    pub fn every_page(&self) -> Vec<(String, String)> {
        self.commit();
        let t = self.pages_tree();
        t.nodes().into_iter().filter_map(|n| t.get_meta(n).ok()).map(|m| (meta_str(&m, "page"), meta_str(&m, "kind"))).collect()
    }

    /// Pages made in a deleted page, or moved there, that no deletion of it had
    /// seen: they go to the top level with all that is in them. Worked out from
    /// the document alone, as for blocks (`give_back`), so all devices make the
    /// same of it. Whether anything was changed
    pub fn free_pages(&mut self) -> Result<bool, Error> {
        self.commit();
        let t = self.pages_tree();
        let mut seen: BTreeMap<TreeID, Option<VersionVector>> = BTreeMap::new();
        let mut free = vec![];
        for n in t.nodes() {
            if !t.is_node_deleted(&n).unwrap_or(false) { continue; }
            // from the page up to the one that was deleted itself
            let mut line = vec![n];
            while let Some(TreeParentId::Node(p)) = t.parent(line[line.len() - 1]) { line.push(p); }
            let Some(top) = line.pop().filter(|_| !line.is_empty()) else { continue };
            // (a shortened copy may not say: then it stays deleted)
            let at = match seen.entry(top) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => e.insert(t.get_last_move_id(&top).and_then(|i| self.at(i).ok())),
            };
            let Some(at) = at else { continue };
            let unseen = |n: &TreeID, at: &VersionVector| t.get_last_move_id(n).is_some_and(|i| !at.includes_id(i));
            // the outermost: what is in it comes with it
            if unseen(&n, at) && !line[1..].iter().any(|p| unseen(p, at)) { free.push((n, top, at.clone())); }
        }
        for (n, top, mut at) in free.iter().cloned() {
            // another device may have deleted it too, and have seen the page
            for d in self.deletions(top, &at)? { at.merge(&self.at(d)?); }
            if t.get_last_move_id(&n).is_some_and(|i| !at.includes_id(i)) { self.undelete("pages", n)?; }
        }
        Ok(!free.is_empty())
    }

    pub fn pages(&self) -> Vec<PageNode> {
        self.commit();
        let t = self.pages_tree();
        children_pages(&t, TreeParentId::Root)
    }

    // every page once, and each under the root: what the moves keep (T11)
    pub fn page_census(&self) -> (usize, usize) {
        let t = self.pages_tree();
        census(&t)
    }
    pub fn block_census(&self) -> (usize, usize) {
        census(&self.blocks_tree())
    }

    // ----- a database: rows, their order, schema and views -----

    pub fn add_row(&mut self, row: &str, index: usize) -> Result<(), Error> {
        let order = self.doc.get_movable_list("order");
        let rows = self.doc.get_map("rows");
        if rows.get(row).is_some() {
            return Err(Error::Refused("row exists".into()));
        }
        rows.insert_container(row, LoroMap::new()).map_err(corrupt)?;
        order.insert(index.min(order.len()), row).map_err(corrupt)?;
        self.commit();
        Ok(())
    }

    pub fn move_row(&mut self, from: usize, to: usize) -> Result<(), Error> {
        let order = self.doc.get_movable_list("order");
        let n = order.len();
        if from >= n || to >= n {
            return Err(Error::Refused("no such position".into()));
        }
        order.mov(from, to).map_err(corrupt)?;
        self.commit();
        Ok(())
    }

    /// A row to right behind another, or before all of them. Nothing where one is not there
    pub fn place_row(&mut self, row: &str, after: Option<&str>) -> Result<(), Error> {
        let order = self.doc.get_movable_list("order");
        let at = |id: &str| (0..order.len()).find(|i| self.order_at(&order, *i).as_deref() == Some(id));
        let Some(from) = at(row) else { return Ok(()) };
        let to = match after { None => 0, Some(a) => match at(a) { Some(i) if i < from => i + 1, Some(i) => i, None => return Ok(()) } };
        if from == to { return Ok(()); }
        self.move_row(from, to)
    }

    /// Takes a row off the table: its cells stay, so it can be put back
    pub fn delete_row(&mut self, row: &str) -> Result<(), Error> {
        let order = self.doc.get_movable_list("order");
        // (it is there twice where two devices put it back)
        for i in (0..order.len()).rev() {
            if self.order_at(&order, i).as_deref() == Some(row) { order.delete(i, 1).map_err(corrupt)?; }
        }
        // marked too: moved on another device meanwhile, it would be in the order again
        self.doc.get_map("gone_rows").insert(row, true).map_err(corrupt)?;
        self.commit();
        Ok(())
    }

    // The rows an older app deleted: it took their cells out of the table, which
    // the changes still have
    fn erased(&self) -> BTreeMap<String, Option<loro::ContainerID>> {
        let mut made = self.rows_made.borrow_mut();
        let now = self.doc.oplog_vv();
        if made.upto != now {
            // (a change that cannot be read says nothing of a row)
            let new = self.doc.export_json_updates_without_peer_compression(&made.upto, &now).ok().and_then(|c| serde_json::to_value(c).ok()).unwrap_or_default();
            for c in new["changes"].as_array().into_iter().flatten() {
                let peer = c["id"].as_str().and_then(|i| i.split_once('@')).and_then(|(_, p)| p.parse().ok()).unwrap_or(0);
                for (i, o) in c["ops"].as_array().into_iter().flatten().enumerate() {
                    if o["container"] != "cid:root-rows:Map" { continue; }
                    let Some(row) = o["content"]["key"].as_str() else { continue };
                    let cells = o["content"]["value"].as_str().and_then(|v| loro::ContainerID::try_from(v.trim_start_matches("🦜:")).ok());
                    let at = (c["lamport"].as_u64().unwrap_or(0) as u32 + i as u32, peer);
                    let was = made.rows.entry(row.to_string()).or_insert((at, None));
                    if cells.is_some() && (was.1.is_none() || was.0 < at) { *was = (at, cells); }
                }
            }
            made.upto = now;
        }
        let rows = self.doc.get_map("rows");
        made.rows.iter().filter(|(k, _)| rows.get(k).is_none()).map(|(k, (_, c))| (k.clone(), c.clone().filter(|c| self.doc.has_container(c)))).collect()
    }

    fn cells(&self, of: &loro::ContainerID) -> Vec<(String, LoroValue)> {
        match self.doc.get_map(of.clone()).get_deep_value() { LoroValue::Map(m) => m.iter().map(|(k, v)| (k.clone(), v.clone())).collect(), _ => vec![] }
    }

    /// A deleted row at the end of the table, with its cells. Whether they are
    /// known: an older app took them away, and a copy without its history has them no more
    pub fn put_back_row(&mut self, row: &str) -> Result<bool, Error> {
        self.commit();
        let mut known = true;
        if !self.gone_rows().contains_key(row) { return Err(Error::Refused("no such row".into())); }
        if let Some(was) = self.erased().remove(row) {
            let cells = was.as_ref().map(|c| self.cells(c));
            known = cells.is_some();
            let m = self.doc.get_map("rows").insert_container(row, LoroMap::new()).map_err(corrupt)?;
            for (k, v) in cells.unwrap_or_default() { m.insert(&k, v).map_err(corrupt)?; }
        }
        self.doc.get_map("gone_rows").delete(row).map_err(corrupt)?;
        let order = self.doc.get_movable_list("order");
        if !(0..order.len()).any(|i| self.order_at(&order, i).as_deref() == Some(row)) { order.push(row).map_err(corrupt)?; }
        self.commit();
        Ok(known)
    }

    fn order_at(&self, order: &loro::LoroMovableList, i: usize) -> Option<String> {
        match order.get(i)? { ValueOrContainer::Value(LoroValue::String(s)) => Some(s.to_string()), _ => None }
    }

    pub fn set_cell(&mut self, row: &str, prop: &str, v: &Value) -> Result<(), Error> {
        let rows = self.doc.get_map("rows");
        let Some(ValueOrContainer::Container(Container::Map(m))) = rows.get(row) else {
            return Err(Error::Refused("no such row".into()));
        };
        m.insert(prop, value_to_loro(v)).map_err(corrupt)?;
        self.commit();
        Ok(())
    }

    pub fn order(&self) -> Vec<String> {
        let LoroValue::List(l) = self.doc.get_movable_list("order").get_value() else { return vec![] };
        let mut seen = std::collections::BTreeSet::new();
        let (rows, gone) = (self.doc.get_map("rows"), self.doc.get_map("gone_rows"));
        l.iter()
            .filter_map(|v| v.as_string().map(|s| s.to_string()))
            .filter(|s| rows.get(s).is_some() && gone.get(s).is_none() && seen.insert(s.clone()))
            .collect()
    }

    pub fn rows(&self) -> BTreeMap<String, BTreeMap<String, Value>> {
        let on: std::collections::BTreeSet<String> = self.order().into_iter().collect();
        self.all_rows().into_iter().filter(|(k, _)| on.contains(k)).collect()
    }

    /// The deleted rows
    pub fn gone_rows(&self) -> BTreeMap<String, BTreeMap<String, Value>> {
        let on: std::collections::BTreeSet<String> = self.order().into_iter().collect();
        let erased = self.erased().into_iter().map(|(k, c)| (k, c.map(|c| self.cells(&c)).unwrap_or_default().into_iter().map(|(p, x)| (p, loro_to_value(&x))).collect()));
        self.all_rows().into_iter().filter(|(k, _)| !on.contains(k)).chain(erased).collect()
    }

    fn all_rows(&self) -> BTreeMap<String, BTreeMap<String, Value>> {
        self.commit();
        let LoroValue::Map(m) = self.doc.get_map("rows").get_deep_value() else { return BTreeMap::new() };
        m.iter()
            .map(|(k, v)| {
                let cells = match v {
                    LoroValue::Map(c) => c.iter().map(|(p, x)| (p.clone(), loro_to_value(x))).collect(),
                    _ => BTreeMap::new(),
                };
                (k.clone(), cells)
            })
            .collect()
    }

    pub fn set_schema(&mut self, prop: &str, def: &serde_json::Value) -> Result<(), Error> {
        self.doc.get_map("schema").insert(prop, json_to_loro(def)).map_err(corrupt)?;
        self.commit();
        Ok(())
    }
    /// Takes a column off the table: what it was and its cells stay
    pub fn remove_schema(&mut self, prop: &str) -> Result<(), Error> {
        let schema = self.doc.get_map("schema");
        if let Some(was) = schema.get(prop) {
            self.doc.get_map("gone").insert(prop, was.get_deep_value()).map_err(corrupt)?;
        }
        schema.delete(prop).map_err(corrupt)?;
        self.commit();
        Ok(())
    }

    /// The deleted columns
    pub fn gone_schema(&self) -> BTreeMap<String, serde_json::Value> {
        let here = self.schema();
        map_json(&self.doc.get_map("gone").get_deep_value()).into_iter().filter(|(k, _)| !here.contains_key(k)).collect()
    }

    pub fn put_back_schema(&mut self, prop: &str) -> Result<(), Error> {
        let was = self.gone_schema().remove(prop).ok_or_else(|| Error::Refused("no such column".into()))?;
        self.set_schema(prop, &was)
    }

    pub fn schema(&self) -> BTreeMap<String, serde_json::Value> {
        map_json(&self.doc.get_map("schema").get_deep_value())
    }
    pub fn set_view(&mut self, view: &str, def: &serde_json::Value) -> Result<(), Error> {
        self.doc.get_map("views").insert(view, json_to_loro(def)).map_err(corrupt)?;
        self.commit();
        Ok(())
    }
    pub fn views(&self) -> BTreeMap<String, serde_json::Value> {
        map_json(&self.doc.get_map("views").get_deep_value())
    }

    // ----- comments and the inbox: plain maps and lists of entries -----

    pub fn put_entry(&mut self, map: &str, key: &str, v: &serde_json::Value) -> Result<(), Error> {
        if !["threads", "entries", "reactions", "meta", "emoji"].contains(&map) {
            return Err(Error::Refused(map.into()));
        }
        self.doc.get_map(map).insert(key, json_to_loro(v)).map_err(corrupt)?;
        self.commit();
        Ok(())
    }
    pub fn entries(&self, map: &str) -> BTreeMap<String, serde_json::Value> {
        map_json(&self.doc.get_map(map).get_deep_value())
    }
}

// one operation of an update, as Loro writes it in JSON: a page in the
// sidebar, a row, a place in the row order, or a block made a page or database
fn creates(op: &serde_json::Value) -> bool {
    let c = op["container"].as_str().unwrap_or("");
    let content = &op["content"];
    let kind = content["type"].as_str().unwrap_or("");
    let root = |name: &str| c.starts_with(&format!("cid:root-{name}:"));
    (root("pages") && kind == "create")
        || (root("rows") && kind == "insert")
        || (root("order") && kind == "insert")
        || (kind == "insert" && content["key"] == "type" && matches!(content["value"].as_str(), Some("page" | "database")))
}

// every live page, row and page-typed block, by ID
fn alive(d: &LoroDoc) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    let pages = d.get_tree("pages");
    for n in pages.nodes() {
        if !pages.is_node_deleted(&n).unwrap_or(true) {
            out.insert(format!("page {n}"));
        }
    }
    if let LoroValue::Map(m) = d.get_map("rows").get_value() {
        out.extend(m.keys().map(|k| format!("row {k}")));
    }
    let blocks = d.get_tree("blocks");
    for n in blocks.nodes() {
        if blocks.is_node_deleted(&n).unwrap_or(true) {
            continue;
        }
        let typed = blocks.get_meta(n).ok().and_then(|m| m.get("type")).is_some_and(|v| {
            matches!(v, ValueOrContainer::Value(LoroValue::String(s)) if s.as_str() == "page" || s.as_str() == "database")
        });
        if typed {
            out.insert(format!("block {n}"));
        }
    }
    out
}

// nodes deleted in either tree, as Loro writes their IDs in JSON
fn deleted_nodes(d: &LoroDoc) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    for t in [d.get_tree("pages"), d.get_tree("blocks")] {
        for n in t.nodes() {
            if t.is_node_deleted(&n).unwrap_or(false) {
                out.insert(n.to_string());
            }
        }
    }
    out
}

fn census(t: &LoroTree) -> (usize, usize) {
    let nodes = t.nodes();
    let mut live = 0;
    let mut reach = 0;
    for n in &nodes {
        if t.is_node_deleted(n).unwrap_or(true) {
            continue;
        }
        live += 1;
        let mut cur = *n;
        for _ in 0..=nodes.len() {
            match t.parent(cur) {
                Some(TreeParentId::Root) => {
                    reach += 1;
                    break;
                }
                Some(TreeParentId::Node(p)) => cur = p,
                _ => break,
            }
        }
    }
    (live, reach)
}

fn tree_id(s: &str) -> Result<TreeID, Error> {
    TreeID::try_from(s).map_err(|_| Error::NoSuchBlock)
}

// where a block stood in `past`, as a place in the tree now: behind the nearest
// one before it that is still there
fn stood(past: &LoroTree, now: &LoroTree, block: TreeID) -> (TreeParentId, usize) {
    let here = |n: &TreeID| !now.is_node_deleted(n).unwrap_or(true);
    let parent = past.parent(block).unwrap_or(TreeParentId::Root);
    let kids = past.children(parent).unwrap_or_default();
    let parent = match parent { TreeParentId::Node(p) if !here(&p) => TreeParentId::Root, p => p };
    let i = kids.iter().position(|k| *k == block).unwrap_or(kids.len());
    let now = now.children(parent).unwrap_or_default();
    (parent, kids[..i].iter().rev().find_map(|k| now.iter().position(|n| n == k)).map_or(0, |i| i + 1))
}

fn parent_of(p: Option<&str>) -> Result<TreeParentId, Error> {
    Ok(match p {
        None => TreeParentId::Root,
        Some(s) => TreeParentId::Node(tree_id(s)?),
    })
}

fn meta_str(m: &LoroMap, k: &str) -> String {
    match m.get(k) {
        Some(ValueOrContainer::Value(LoroValue::String(s))) => s.to_string(),
        _ => String::new(),
    }
}

fn children_blocks(t: &LoroTree, p: TreeParentId) -> Vec<Block> {
    let Some(kids) = t.children(p) else { return vec![] };
    kids.into_iter()
        .filter(|k| !t.is_node_deleted(k).unwrap_or(true))
        .map(|k| {
            let meta = t.get_meta(k).expect("node meta");
            let text = match meta.get("text") {
                Some(ValueOrContainer::Container(Container::Text(x))) => spans(&x),
                _ => vec![],
            };
            let props = match meta.get("props") {
                Some(ValueOrContainer::Container(Container::Map(m))) => map_json(&m.get_deep_value()),
                _ => BTreeMap::new(),
            };
            Block { id: k.to_string(), kind: meta_str(&meta, "type"), props, text, children: children_blocks(t, TreeParentId::Node(k)) }
        })
        .collect()
}

/// What a page's sidebar entry may hold of its look, each a value of its own, so that two
/// devices change two of them at once: its cover, its font, and whether its text is small,
/// its lines go over the whole width and it is locked. An app that knows none keeps them
pub const FORM: &str = "form";
pub const CELL: &str = "cell/";
fn of_form(key: &str) -> bool { key == FORM || key.strip_prefix(CELL).is_some_and(|c| !c.is_empty() && c.len() <= 80) }
pub const LOOK: [&str; 5] = ["cover", "font", "small", "wide", "lock"];
const STARRED: &str = "starred";

// the picture that stands for the icon, while that is the one it was put beside
fn own_icon(m: &LoroMap) -> String {
    serde_json::from_str::<(String, String)>(&meta_str(m, "own")).ok().filter(|(_, icon)| *icon == meta_str(m, "icon")).map(|(own, _)| own).unwrap_or_default()
}

fn children_pages(t: &LoroTree, p: TreeParentId) -> Vec<PageNode> {
    let Some(kids) = t.children(p) else { return vec![] };
    kids.into_iter()
        .filter(|k| !t.is_node_deleted(k).unwrap_or(true))
        .map(|k| {
            let m = t.get_meta(k).expect("node meta");
            PageNode {
                id: k.to_string(),
                page: meta_str(&m, "page"),
                title: meta_str(&m, "title"),
                icon: meta_str(&m, "icon"),
                own: own_icon(&m),
                look: LOOK.iter().map(|k| (k.to_string(), meta_str(&m, k))).filter(|(_, v)| !v.is_empty()).collect(),
                form: m.keys().filter(|k| of_form(k)).map(|k| (k.to_string(), meta_str(&m, &k))).filter(|(_, v)| !v.is_empty()).collect(),
                kind: meta_str(&m, "kind"),
                children: children_pages(t, TreeParentId::Node(k)),
            }
        })
        .collect()
}

fn spans(t: &LoroText) -> Vec<Span> {
    delta_spans(t.to_delta())
}
fn delta_spans(d: Vec<loro::TextDelta>) -> Vec<Span> {
    d.into_iter()
        .filter_map(|d| match d {
            loro::TextDelta::Insert { insert, attributes } => Some(Span {
                text: insert,
                marks: attributes
                    .map(|a| a.into_iter().filter(|(_, v)| !matches!(v, LoroValue::Null)).map(|(k, v)| (k, loro_json(&v))).collect())
                    .unwrap_or_default(),
            }),
            _ => None,
        })
        .collect()
}

pub fn loro_json(v: &LoroValue) -> serde_json::Value {
    use serde_json::Value as J;
    match v {
        LoroValue::Null => J::Null,
        LoroValue::Bool(b) => J::Bool(*b),
        LoroValue::Double(d) => serde_json::Number::from_f64(*d).map_or(J::Null, J::Number),
        LoroValue::I64(i) => J::from(*i),
        LoroValue::String(s) => J::String(s.to_string()),
        LoroValue::Binary(b) => J::Array(b.iter().map(|x| J::from(*x)).collect()),
        LoroValue::List(l) => J::Array(l.iter().map(loro_json).collect()),
        LoroValue::Map(m) => J::Object(m.iter().map(|(k, v)| (k.clone(), loro_json(v))).collect::<BTreeMap<_, _>>().into_iter().collect()),
        LoroValue::Container(c) => J::String(c.to_string()),
    }
}

fn canonical(v: &LoroValue) -> serde_json::Value {
    // serde_json's map keeps keys sorted (no preserve_order feature)
    loro_json(v)
}

fn map_json(v: &LoroValue) -> BTreeMap<String, serde_json::Value> {
    match v {
        LoroValue::Map(m) => m.iter().map(|(k, v)| (k.clone(), loro_json(v))).collect(),
        _ => BTreeMap::new(),
    }
}

pub fn json_to_loro(v: &serde_json::Value) -> LoroValue {
    use serde_json::Value as J;
    match v {
        J::Null => LoroValue::Null,
        J::Bool(b) => LoroValue::Bool(*b),
        J::Number(n) => n.as_i64().map(LoroValue::I64).unwrap_or_else(|| LoroValue::Double(n.as_f64().unwrap_or(0.0))),
        J::String(s) => LoroValue::from(s.as_str()),
        J::Array(a) => LoroValue::from(a.iter().map(json_to_loro).collect::<Vec<_>>()),
        J::Object(o) => {
            let m: std::collections::HashMap<String, LoroValue> = o.iter().map(|(k, v)| (k.clone(), json_to_loro(v))).collect();
            LoroValue::from(m)
        }
    }
}

// cells keep the formula language's values, tagged so a date stays a date
pub fn value_to_loro(v: &Value) -> LoroValue {
    json_to_loro(&serde_json::to_value(v).unwrap_or(serde_json::Value::Null))
}

pub fn loro_to_value(v: &LoroValue) -> Value {
    serde_json::from_value(loro_json(v)).unwrap_or(Value::Empty)
}
