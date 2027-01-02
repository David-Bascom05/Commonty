//! Undo and redo of a page: this device's own edits, a step at a time. The
//! engine's own undo manager is not used: it sees only what is edited in the
//! document it watches, and an edit made on a page as it was drawn comes in as
//! a change (`follow`). Each edit is kept as what takes it back, by the letters
//! and the block it was made on, never by a place: so it holds in either copy,
//! and whatever others wrote since stays. In memory only: gone with the document

use super::*;
use loro::cursor::{Cursor, PosType, Side};
use loro::ContainerTrait;
use std::collections::{HashMap, HashSet};

type Json = serde_json::Value;

/// How many steps can be taken back, and how much text they hold at most
pub const MAX_STEPS: usize = 200;
const MAX_WEIGHT: usize = 4 << 20;

// `len` letters whose IDs follow on from `id`
type Letters = (ID, usize);

#[derive(Clone, Debug)]
struct Run {
    id: ID,
    text: String,
    marks: BTreeMap<String, Json>,
}

// an edit, as what takes it back needs it
#[derive(Clone, Debug)]
enum Did {
    Wrote { block: String, letters: Vec<Letters> },
    // `after`: the letter before them; `at`: their place, for when that says nothing
    Cut { block: String, after: Option<ID>, at: usize, runs: Vec<Run> },
    Marked { block: String, key: String, was: Vec<(Letters, Json)>, now: Json },
    Kind { block: String, was: String, now: String },
    Prop { block: String, key: String, was: Json, now: Json },
    // `had`: the letters in it that are this device's to take away with it
    Added { block: String, had: Vec<Letters> },
    Deleted { block: String, parent: TreeParentId, behind: Option<TreeID>, index: usize, runs: Vec<Run> },
    Moved { block: String, parent: TreeParentId, behind: Option<TreeID>, index: usize },
    Other { what: String, was: String, now: String },
}

/// The edits made in one of the two copies of a page, for the other to keep
#[derive(Debug, Default)]
pub struct Tracked(Vec<Did>);

struct Step {
    key: Option<u64>,
    did: Vec<Did>,
}

/// What an undo or a redo changed besides the page's blocks
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Undone {
    /// The block to show, and the place in its text (in UTF-16 units)
    pub at: Option<(String, usize)>,
    /// What `track_other` was told, for the caller to take back: what, what it is made to be, what it was
    pub other: Vec<(String, String, String)>,
}

#[derive(Default)]
pub(crate) struct Steps {
    on: bool,
    did: Vec<Did>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    // letters that came back are new ones: which stands for which
    again: HashMap<ID, ID>,
}

impl Steps {
    pub(crate) fn letter(&self, mut id: ID) -> ID {
        while let Some(new) = self.again.get(&id) { id = *new; }
        id
    }
    fn letters(&self, of: impl IntoIterator<Item = Letters>) -> HashSet<ID> {
        of.into_iter().flat_map(|(id, n)| (0..n as i32).map(move |i| ID::new(id.peer, id.counter + i))).map(|id| self.letter(id)).collect()
    }
    pub(crate) fn pause(&mut self) -> bool { std::mem::take(&mut self.on) }
    pub(crate) fn resume(&mut self, on: bool) { self.on = on; }
    fn push(&mut self, d: Did) {
        add(&mut self.did, d);
    }
}

// typing on is one edit, however many keys it was
fn add(to: &mut Vec<Did>, d: Did) {
    if let (Did::Wrote { block, letters }, Some(Did::Wrote { block: b, letters: l })) = (&d, to.last_mut()) {
        if b == block {
            for x in letters { follow_on(l, *x); }
            return;
        }
    }
    // and so is a title typed on
    if let (Did::Other { what, was, now }, Some(Did::Other { what: w, now: n, .. })) = (&d, to.last_mut()) {
        if w == what && n == was {
            n.clone_from(now);
            return;
        }
    }
    to.push(d);
}

fn follow_on(l: &mut Vec<Letters>, x: Letters) {
    match l.last_mut() {
        Some((id, n)) if id.peer == x.0.peer && id.counter + *n as i32 == x.0.counter => *n += x.1,
        _ => l.push(x),
    }
}

fn weight(s: &Step) -> usize {
    let runs = |r: &Vec<Run>| r.iter().map(|r| r.text.len() + 100).sum::<usize>();
    s.did.iter().map(|d| 100 + match d {
        Did::Cut { runs: r, .. } | Did::Deleted { runs: r, .. } => runs(r),
        Did::Wrote { letters: l, .. } | Did::Added { had: l, .. } => l.len() * 24,
        Did::Marked { was, .. } => was.len() * 100,
        Did::Prop { was, now, .. } => was.to_string().len() + now.to_string().len(),
        Did::Other { was, now, .. } => was.len() + now.len(),
        Did::Kind { .. } | Did::Moved { .. } => 0,
    }).sum()
}

fn id_at(t: &LoroText, i: usize) -> Option<ID> {
    t.get_cursor(i, Side::Middle).and_then(|c| c.id)
}
fn ids(t: &LoroText, from: usize, to: usize) -> Vec<Letters> {
    let mut out = vec![];
    for id in (from..to).filter_map(|i| id_at(t, i)) { follow_on(&mut out, (id, 1)); }
    out
}
// the letters from..to with their marks
fn runs(t: &LoroText, from: usize, to: usize) -> Vec<Run> {
    if from >= to { return vec![]; }
    let mut out: Vec<Run> = vec![];
    let mut i = from;
    for s in delta_spans(t.slice_delta(from, to, PosType::Unicode).unwrap_or_default()) {
        let mut next = None;
        for c in s.text.chars() {
            let Some(id) = id_at(t, i) else { continue };
            i += 1;
            match out.last_mut() {
                Some(r) if next == Some(id) => r.text.push(c),
                _ => out.push(Run { id, text: c.to_string(), marks: s.marks.clone() }),
            }
            next = Some(ID::new(id.peer, id.counter + 1));
        }
    }
    out
}
fn unicode(t: &LoroText, at: usize) -> usize {
    t.convert_pos(at, PosType::Utf16, PosType::Unicode).unwrap_or(0)
}
fn utf16(t: &LoroText, at: usize) -> usize {
    t.convert_pos(at, PosType::Unicode, PosType::Utf16).unwrap_or_else(|| t.len_utf16())
}

// ----- what the edits tell -----

impl Doc {
    /// From here on the edits made in this copy can be taken back, once `keep_step` has them
    pub fn track_undo(&mut self) {
        self.steps.on = true;
    }

    /// The edits since `track_undo`; those after this one are not tracked
    pub fn tracked(&mut self) -> Tracked {
        self.steps.on = false;
        Tracked(std::mem::take(&mut self.steps.did))
    }

    /// Something of the page that is kept elsewhere (its title) went from `was` to `now`
    pub fn track_other(&mut self, what: &str, was: &str, now: &str) {
        if self.steps.on && was != now { self.steps.push(Did::Other { what: what.into(), was: was.into(), now: now.into() }); }
    }

    /// Makes edits one step to take back; of the last one, when that has the same `key`
    pub fn keep_step(&mut self, t: Tracked, key: Option<u64>) {
        if t.0.is_empty() { return; }
        let s = &mut self.steps;
        s.redo.clear();
        if s.undo.is_empty() { s.again.clear(); }
        match s.undo.last_mut() {
            Some(last) if key.is_some() && last.key == key => for d in t.0 { add(&mut last.did, d); },
            _ => s.undo.push(Step { key, did: t.0 }),
        }
        let mut all: usize = s.undo.iter().map(weight).sum();
        let mut drop = 0;
        // (the last one always stays, however large)
        while drop + 1 < s.undo.len() && (s.undo.len() - drop > MAX_STEPS || all > MAX_WEIGHT) {
            all -= weight(&s.undo[drop]);
            drop += 1;
        }
        s.undo.drain(..drop);
    }

    /// Takes back the last step; None when there is none
    pub fn undo(&mut self) -> Result<Option<Undone>, Error> {
        let t = self.tracked();
        self.keep_step(t, None);
        self.back(true)
    }

    /// Makes the last step taken back again
    pub fn redo(&mut self) -> Result<Option<Undone>, Error> {
        self.back(false)
    }

    pub fn can_undo(&self) -> (bool, bool) {
        (!self.steps.undo.is_empty(), !self.steps.redo.is_empty())
    }

    fn back(&mut self, undo: bool) -> Result<Option<Undone>, Error> {
        // one that others have since undone themselves changes nothing: the one before it, then
        while let Some(step) = if undo { self.steps.undo.pop() } else { self.steps.redo.pop() } {
            self.track_undo();
            let (mut at, mut other, mut failed) = (vec![], vec![], None);
            for d in step.did.into_iter().rev() {
                if let Did::Other { what, was, now } = d {
                    self.track_other(&what, &now, &was);
                    other.push((what, was, now));
                    continue;
                }
                if let Err(e) = self.take_back(d, &mut at) { failed = Some(e); break; }
            }
            let Tracked(did) = self.tracked();
            let done = !did.is_empty();
            if done { if undo { &mut self.steps.redo } else { &mut self.steps.undo }.push(Step { key: None, did }); }
            if let Some(e) = failed { return Err(e); }
            if done {
                let at = at.into_iter().find_map(|(b, i): (String, usize)| Some((utf16(&self.text_there(&b)?, i), b))).map(|(i, b)| (b, i));
                return Ok(Some(Undone { at, other }));
            }
        }
        Ok(None)
    }

    pub(crate) fn did_splice(&mut self, id: &str, t: &LoroText, pos: usize, delete: usize) {
        if !self.steps.on || delete == 0 { return; }
        let (from, to) = (unicode(t, pos), unicode(t, pos + delete));
        self.steps.push(Did::Cut { block: id.into(), after: from.checked_sub(1).and_then(|i| id_at(t, i)), at: from, runs: runs(t, from, to) });
    }
    pub(crate) fn did_write(&mut self, id: &str, t: &LoroText, pos: usize, insert: &str) {
        if !self.steps.on || insert.is_empty() { return; }
        let from = unicode(t, pos);
        self.steps.push(Did::Wrote { block: id.into(), letters: ids(t, from, from + insert.chars().count()) });
    }
    pub(crate) fn did_mark(&mut self, id: &str, t: &LoroText, start: usize, end: usize, key: &str, now: &Json) {
        if !self.steps.on { return; }
        let now = if now == &Json::Bool(false) { Json::Null } else { now.clone() };
        let was: Vec<(Letters, Json)> = runs(t, unicode(t, start), unicode(t, end)).into_iter()
            .map(|r| ((r.id, r.text.chars().count()), r.marks.get(key).cloned().unwrap_or(Json::Null))).filter(|(_, was)| *was != now).collect();
        if !was.is_empty() { self.steps.push(Did::Marked { block: id.into(), key: key.into(), was, now }); }
    }
    pub(crate) fn did_kind(&mut self, id: &str, was: String, now: &str) {
        if self.steps.on && was != now { self.steps.push(Did::Kind { block: id.into(), was, now: now.into() }); }
    }
    pub(crate) fn did_prop(&mut self, id: &str, key: &str, was: Json, now: &Json) {
        if self.steps.on && was != *now { self.steps.push(Did::Prop { block: id.into(), key: key.into(), was, now: now.clone() }); }
    }
    pub(crate) fn did_add(&mut self, id: &str) {
        if self.steps.on { self.steps.push(Did::Added { block: id.into(), had: vec![] }); }
    }
    // `was`: where it stood
    pub(crate) fn did_move(&mut self, id: &str, was: Option<Place>) {
        let (true, Some((parent, behind, index))) = (self.steps.on, was) else { return };
        self.steps.push(Did::Moved { block: id.into(), parent, behind, index });
    }
    // (asked before it goes)
    pub(crate) fn did_delete(&mut self, id: &str) {
        if !self.steps.on { return; }
        let (t, Ok(n)) = (self.blocks_tree(), tree_id(id)) else { return };
        let Some((parent, behind, index)) = stands(&t, n) else { return };
        let runs = self.text_there(id).map_or(vec![], |x| runs(&x, 0, x.len_unicode()));
        self.steps.push(Did::Deleted { block: id.into(), parent, behind, index, runs });
    }
}

// where a block stands: in what, behind what, and at which place
type Place = (TreeParentId, Option<TreeID>, usize);
pub(crate) fn stands(t: &LoroTree, n: TreeID) -> Option<Place> {
    if t.is_node_deleted(&n).unwrap_or(true) { return None; }
    let parent = t.parent(n)?;
    let kids = t.children(parent).unwrap_or_default();
    let index = kids.iter().position(|k| *k == n).unwrap_or(kids.len());
    Some((parent, index.checked_sub(1).map(|i| kids[i]), index))
}

// ----- taking one back, itself an edit that is tracked -----

impl Doc {
    fn take_back(&mut self, d: Did, at: &mut Vec<(String, usize)>) -> Result<(), Error> {
        match d {
            Did::Wrote { block, letters } => {
                if let Some(i) = self.cut(&block, &letters)? { at.push((block, i)); }
            }
            Did::Cut { block, after, at: place, runs } => {
                if let Some(i) = self.write_again(&block, after, place, runs)? { at.push((block, i)); }
            }
            Did::Marked { block, key, was, now } => {
                let Some(t) = self.text_there(&block) else { return Ok(()) };
                for (letters, was) in was {
                    for (from, to) in standing(&t, &self.steps.letters([letters])) {
                        // where someone else has changed the look since, theirs stays
                        let mut i = from;
                        for s in delta_spans(t.slice_delta(from, to, PosType::Unicode).map_err(corrupt)?) {
                            let next = i + s.text.chars().count();
                            if *s.marks.get(&key).unwrap_or(&Json::Null) == now { self.mark(&block, utf16(&t, i), utf16(&t, next), &key, &was)?; }
                            i = next;
                        }
                        at.push((block.clone(), to));
                    }
                }
            }
            Did::Kind { block, was, now } => {
                let Ok(meta) = self.block_meta(&block) else { return Ok(()) };
                if meta_str(&meta, "type") == now {
                    self.set_block_type(&block, &was)?;
                    at.push((block, usize::MAX));
                }
            }
            Did::Prop { block, key, was, now } => {
                if self.block_meta(&block).is_ok() && self.prop(&block, &key) == now {
                    self.set_block_prop(&block, &key, &was)?;
                    at.push((block, usize::MAX));
                }
            }
            Did::Added { block, had } => {
                let Some(t) = self.text_there(&block) else {
                    if self.block_meta(&block).is_ok() { self.delete_block(&block)?; }
                    return Ok(());
                };
                let mine = self.steps.letters(had.iter().copied());
                // someone else has written in it, or in what is in it: their words stay
                let not_mine = |t: &LoroText| (0..t.len_unicode()).filter_map(|i| id_at(t, i)).any(|id| !mine.contains(&id));
                let inside = self.inside(&block);
                if not_mine(&t) || inside.iter().any(|b| self.text_there(b).is_some_and(|t| not_mine(&t))) {
                    for b in inside.iter().chain([&block]) { self.cut(b, &had)?; }
                    return Ok(());
                }
                let (tree, n) = (self.blocks_tree(), tree_id(&block)?);
                let kids = tree.parent(n).and_then(|p| tree.children(p)).unwrap_or_default();
                let i = kids.iter().position(|k| *k == n).unwrap_or(0);
                self.delete_block(&block)?;
                if let Some(k) = kids.get(if i > 0 { i - 1 } else { 1 }) { at.push((k.to_string(), if i > 0 { usize::MAX } else { 0 })); }
            }
            Did::Moved { block, parent, behind, index } => {
                let (tree, n) = (self.blocks_tree(), tree_id(&block)?);
                // moved by someone else since, or gone: it stays so
                if tree.get_last_move_id(&n).is_none_or(|id| id.peer != self.peer) { return Ok(()); }
                let Some(was) = stands(&tree, n) else { return Ok(()) };
                self.put_at(n, parent, behind, index)?;
                self.did_move(&block, Some(was));
                at.push((block, usize::MAX));
            }
            Did::Deleted { block, parent, behind, index, runs } => {
                let (tree, n) = (self.blocks_tree(), tree_id(&block)?);
                if tree.is_node_deleted(&n).unwrap_or(false) {
                    self.undelete("blocks", n)?;
                    self.put_at(n, parent, behind, index)?;
                    let mut had = vec![];
                    for t in self.inside(&block).iter().chain([&block]).filter_map(|b| self.text_there(b)) { had.extend(ids(&t, 0, t.len_unicode())); }
                    self.steps.push(Did::Added { block: block.clone(), had });
                }
                // letters of it that another device's change has taken meanwhile
                self.write_again(&block, None, 0, runs)?;
                at.push((block, usize::MAX));
            }
            Did::Other { .. } => {}
        }
        Ok(())
    }

    // every block in this one, however deep
    fn inside(&self, block: &str) -> Vec<String> {
        let (t, mut out) = (self.blocks_tree(), vec![]);
        let mut look: Vec<TreeID> = tree_id(block).into_iter().collect();
        while let Some(n) = look.pop() {
            let kids = t.children(TreeParentId::Node(n)).unwrap_or_default();
            out.extend(kids.iter().map(TreeID::to_string));
            look.extend(kids);
        }
        out
    }

    // back to a place it had
    fn put_at(&mut self, n: TreeID, parent: TreeParentId, behind: Option<TreeID>, index: usize) -> Result<(), Error> {
        let tree = self.blocks_tree();
        let parent = match parent { TreeParentId::Node(p) if tree.is_node_deleted(&p).unwrap_or(true) => TreeParentId::Root, p => p };
        let kids: Vec<TreeID> = tree.children(parent).unwrap_or_default().into_iter().filter(|k| *k != n).collect();
        let i = behind.and_then(|b| kids.iter().position(|k| *k == b)).map_or(index, |i| i + 1);
        tree.mov_to(n, parent, i.min(kids.len())).map_err(corrupt)?;
        self.commit();
        Ok(())
    }

    fn prop(&self, block: &str, key: &str) -> Json {
        match self.block_meta(block).ok().and_then(|m| m.get("props")) {
            Some(ValueOrContainer::Container(Container::Map(m))) => m.get(key).map_or(Json::Null, |v| loro_json(&v.get_deep_value())),
            _ => Json::Null,
        }
    }

    // takes away what is still there of these letters; where the first stood
    fn cut(&mut self, block: &str, letters: &[Letters]) -> Result<Option<usize>, Error> {
        let Some(t) = self.text_there(block) else { return Ok(None) };
        let there = standing(&t, &self.steps.letters(letters.iter().copied()));
        for (from, to) in there.iter().rev() {
            let (s, e) = (utf16(&t, *from), utf16(&t, *to));
            self.splice(block, s, e - s, "")?;
        }
        Ok(there.first().map(|r| r.0))
    }

    // writes the letters that are gone again, each behind the one it stood behind; where they end
    fn write_again(&mut self, block: &str, after: Option<ID>, at: usize, runs: Vec<Run>) -> Result<Option<usize>, Error> {
        let Some(t) = self.text_there(block) else { return Ok(None) };
        let place = |d: &Doc, id: ID, or: usize| {
            let c = Cursor::new(Some(d.steps.letter(id)), t.id(), Side::Middle, or);
            d.doc.get_cursor_pos(&c).map_or((or.min(t.len_unicode()), false), |p| (p.current.pos, p.update.is_none()))
        };
        let mut pos = after.map_or(0, |id| { let (p, there) = place(self, id, at); p + there as usize });
        let all = self.steps.letters(runs.iter().map(|r| (r.id, r.text.chars().count())));
        let there: HashSet<ID> = standing(&t, &all).into_iter().flat_map(|(a, b)| a..b).filter_map(|i| id_at(&t, i)).collect();
        let mut end = None;
        for r in runs {
            let letters: Vec<(ID, char)> = r.text.chars().enumerate().map(|(i, c)| (self.steps.letter(ID::new(r.id.peer, r.id.counter + i as i32)), c)).collect();
            for part in letters.chunk_by(|a, b| there.contains(&a.0) == there.contains(&b.0)) {
                let last = part[part.len() - 1].0;
                if there.contains(&last) {
                    pos = place(self, last, pos).0 + 1;
                    continue;
                }
                let (n, text) = (part.len(), part.iter().map(|l| l.1).collect::<String>());
                self.splice(block, utf16(&t, pos), 0, &text)?;
                for (i, (old, _)) in part.iter().enumerate() {
                    if let Some(new) = id_at(&t, pos + i) { self.steps.again.insert(*old, new); }
                }
                // with the look they had, not that of what stands beside them now
                let mut i = pos;
                for s in delta_spans(t.slice_delta(pos, pos + n, PosType::Unicode).map_err(corrupt)?) {
                    let next = i + s.text.chars().count();
                    let none = Json::Null;
                    for key in GROWING.iter().chain(FIXED) {
                        let was = r.marks.get(*key).unwrap_or(&none);
                        if s.marks.get(*key).unwrap_or(&none) != was { self.mark(block, utf16(&t, i), utf16(&t, next), key, was)?; }
                    }
                    i = next;
                }
                pos += n;
                end = Some(pos);
            }
        }
        Ok(end)
    }
}

// where these letters stand, as stretches from first to last
fn standing(t: &LoroText, letters: &HashSet<ID>) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = vec![];
    if letters.is_empty() { return out; }
    let mut left = letters.len();
    for i in 0..t.len_unicode() {
        if left == 0 { break; }
        if !id_at(t, i).is_some_and(|id| letters.contains(&id)) { continue; }
        left -= 1;
        match out.last_mut() {
            Some(r) if r.1 == i => r.1 = i + 1,
            _ => out.push((i, i + 1)),
        }
    }
    out
}
