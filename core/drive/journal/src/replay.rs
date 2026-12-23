use crate::{Action, Entry, Ident, Of, Place};
use std::collections::{BTreeMap, BTreeSet};

/// What the store says of a call whose answer was never written down
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Went {
    No,
    As(Place, Ident),
    /// it cannot say: asked, never done or left out unasked
    Unknown,
}

/// The tree a replay is applied to: what is stored now, and over it the
/// changes not sent. `held`: shown as done, not sent until answered
pub trait Tree {
    fn at(&self, s: &Place) -> Ident;
    /// whether a place holds what was met: that version, or the same one
    /// since it was renamed with its folder
    fn still(&self, at: &Place, met: &Ident) -> bool;
    fn empty(&self, folder: &Place) -> bool;
    /// whether the person may write in a space now
    fn writable(&self, space: Option<&str>) -> bool;
    /// whether the call that was to put `ours` at `at` (as version `id`) did
    fn sent(&self, id: Option<(u64, u64)>, at: &Place, ours: &Ident) -> Went;
    /// taken off its place, a folder with what is in it, to be put as `n`
    fn lift(&mut self, from: &Place, n: usize, held: bool);
    /// what was lifted as `n`, put; a folder onto a folder joins it, and a
    /// file in it onto the same bytes is that file. Files in it that went
    /// beside another one: as what, from which place, to which
    fn put(&mut self, n: usize, to: &Place, held: bool) -> Vec<(Ident, Place, Place)>;
    fn make(&mut self, at: &Place, held: bool);
    /// a scratch's bytes, over what is at the place now
    fn write(&mut self, at: &Place, scratch: u64, held: bool);
    fn delete(&mut self, at: &Place, held: bool);
    /// a free name beside `s`
    fn conflict_name(&self, s: &Place) -> Place;
}

/// One file's or folder's change as it was applied
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// by its last entry
    pub of: Of,
    pub from: Option<Place>,
    /// where it stands now; None: gone
    pub to: Option<Place>,
    /// its content: a scratch, or as what it is stored
    pub what: Ident,
    pub held: bool,
    /// it is sent; the places it left are to be cleared (then `Cleared`)
    pub sent: bool,
    /// places it left that still have it
    pub clear: Vec<Place>,
    /// changes to be sent before it (what holds its place, its folder)
    pub after: Vec<Of>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Replayed {
    pub changes: Vec<Change>,
    /// what waits for the person's answer
    pub held: BTreeSet<u64>,
    /// another change came first: left as stored, and said
    pub dropped: Vec<Of>,
    /// appended and flushed before anything new is: what was found sent, and
    /// what stands elsewhere than its entries say from now on
    pub settled: Vec<Action>,
}

// a place as the folders this journal knows see it: below one of them, or
// by its path
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    under: Option<usize>,
    place: Place,
}

#[derive(Clone, Debug)]
struct Step {
    of: Of,
    // None: deleted
    spot: Option<Spot>,
    scratch: Option<u64>,
    held: bool,
    // what went over it, and with which of its steps
    by: Option<(usize, usize)>,
}

// a file or a folder, followed through the entries
#[derive(Clone, Debug)]
struct Thing {
    folder: bool,
    // where it was stored when first met, and as what
    base: Option<(Spot, Ident)>,
    steps: Vec<Step>,
    // how many steps are sent, and where that left it
    sent: usize,
    landed: Option<(Spot, Ident)>,
    // places it left that may still hold it
    old: Vec<(Spot, Ident)>,
    // whether clearing them waits for an answer
    ask: bool,
    // the place it was first met at, as it was called then
    met: Place,
    // the call nobody can say was done
    unsure: Option<u64>,
    // one like it is sent again unasked, and was once already
    again: bool,
    twice: bool,
    // what a call on its way made of it, as was written down later
    will: Option<Ident>,
    now: Place,
}

impl Thing {
    fn new(folder: bool, base: Option<(Spot, Ident)>, now: &Place) -> Thing {
        Thing { folder, base, steps: vec![], sent: 0, landed: None, old: vec![], ask: false, met: now.clone(), unsure: None, again: false, twice: false, will: None, now: now.clone() }
    }
    fn scratch(&self) -> Option<u64> {
        self.steps.iter().rev().find_map(|s| s.scratch)
    }
    // bytes not sent yet
    fn bytes(&self) -> Option<u64> {
        self.steps[self.sent..].iter().rev().find_map(|s| s.scratch)
    }
    fn what(&self) -> Ident {
        if self.folder { Ident::Folder } else { self.bytes().map_or_else(|| self.stored().map_or(Ident::Nothing, |s| s.1.clone()), Ident::Scratch) }
    }
    // where and as what the store has it, as far as the journal knows
    fn stored(&self) -> Option<&(Spot, Ident)> {
        if self.sent > 0 { self.landed.as_ref() } else { self.base.as_ref() }
    }
    fn is(&self, met: &Ident) -> bool {
        match met {
            Ident::Folder => self.folder,
            Ident::Scratch(n) => self.scratch() == Some(*n),
            _ => self.will.as_ref() == Some(met) || (self.bytes().is_none() && self.stored().is_some_and(|(_, i)| i == met)),
        }
    }
    fn gone(&self) -> bool {
        self.steps.last().is_some_and(|s| s.spot.is_none())
    }
    fn held(&self) -> bool {
        (self.unsure.is_some() && !self.gone()) || (self.ask && !self.old.is_empty()) || self.steps[self.sent..].iter().any(|s| s.held)
    }
}

#[derive(Default)]
struct Fold {
    things: Vec<Thing>,
    now: BTreeMap<Place, usize>,
    step: BTreeMap<Of, (usize, usize)>,
    found: Vec<Action>,
    // copies left where they may be another member's
    left: Vec<Of>,
}

impl Fold {
    fn spot(&self, at: &Place) -> Spot {
        let mut dir = at.parent();
        while let Some(d) = dir {
            if let Some(&i) = self.now.get(&d).filter(|i| self.things[**i].folder) {
                let rest = at.below(&d).unwrap_or_default().to_string();
                return Spot { under: Some(i), place: Place { space: at.space.clone(), path: rest } };
            }
            dir = d.parent();
        }
        Spot { under: None, place: at.clone() }
    }

    fn add(&mut self, t: Thing) -> usize {
        let i = self.things.len();
        self.now.insert(t.now.clone(), i);
        self.things.push(t);
        i
    }

    // what an entry found at a place: what this journal has there, else
    // something stored, met for the first time
    fn meet(&mut self, at: &Place, met: &Ident, tree: &dyn Tree) -> Option<usize> {
        if let Some(&i) = self.now.get(at).filter(|i| self.things[**i].is(met)) {
            return Some(i);
        }
        // one that something else hid for a while, or that is met under the
        // version it has since its folder was renamed
        let since = |i: usize| self.things[i].bytes().is_none() && matches!(met, Ident::Stored(..)) && self.stands(i, 0).is_some_and(|p| tree.at(&p) == *met && self.things[i].stored().is_some_and(|s| tree.still(&p, &s.1)));
        let here = |i: &usize| self.things[*i].now == *at && !self.things[*i].gone();
        let hidden = (0..self.things.len()).rev().filter(here).find(|i| self.things[*i].is(met));
        let hidden = hidden.or_else(|| (0..self.things.len()).rev().filter(here).find(|i| since(*i)));
        self.now.remove(at);
        if let Some(i) = hidden {
            self.now.insert(at.clone(), i);
            return Some(i);
        }
        if *met == Ident::Nothing {
            return None;
        }
        let mut spot = self.spot(at);
        // in the one of the joined folders that has it
        if let Some(a) = spot.under {
            let mut parts = [a].into_iter().chain(self.joined(a)).map(|a| Spot { under: Some(a), place: spot.place.clone() });
            spot = parts.find(|s| self.place(s, 0).is_some_and(|p| tree.still(&p, met))).unwrap_or(spot);
        }
        let i = self.things.len();
        if *met == Ident::Folder {
            // what was met in it before goes with it from now on
            for t in &mut self.things {
                let spots = t.base.iter_mut().map(|b| &mut b.0).chain(t.landed.iter_mut().map(|l| &mut l.0)).chain(t.steps.iter_mut().filter_map(|s| s.spot.as_mut()));
                for s in spots.filter(|s| s.under == spot.under) {
                    if let Some(rest) = s.place.below(&spot.place).map(str::to_string) {
                        *s = Spot { under: Some(i), place: Place { space: s.place.space.clone(), path: rest } };
                    }
                }
            }
        }
        Some(self.add(Thing::new(*met == Ident::Folder, Some((spot, met.clone())), at)))
    }

    // folders that were put onto this one, or it onto them: one to the person
    fn joined(&self, i: usize) -> Vec<usize> {
        let t = &self.things[i];
        (0..self.things.len()).filter(|j| *j != i && t.folder && self.things[*j].folder && self.things[*j].now == t.now && !self.things[*j].gone()).take(100).collect()
    }

    fn record(&mut self, i: usize, seq: u64, part: u8, at: Option<&Place>, scratch: Option<u64>, held: bool) {
        let spot = at.map(|p| self.spot(p));
        let of = Of { seq, part };
        self.step.insert(of, (i, self.things[i].steps.len()));
        self.things[i].steps.push(Step { of, spot, scratch, held, by: None });
    }

    // what is not sent of its change did not happen: it is as stored, and
    // what it went over is there still
    fn forget(&mut self, i: usize) {
        let last = self.end(i).cloned();
        let t = &mut self.things[i];
        let (gone, sent) = (t.gone(), t.sent);
        if gone && t.folder && t.steps.len() == sent {
            // sent, and something came back to it: made anew
            let steps = std::mem::take(&mut t.steps);
            steps.iter().for_each(|s| {
                self.step.remove(&s.of);
            });
            let of = steps[sent - 1].of;
            (t.base, t.landed, t.sent) = (None, None, 0);
            t.old.clear();
            t.steps.push(Step { of, spot: last, scratch: None, held: false, by: None });
            self.step.insert(of, (i, 0));
            let at = t.now.clone();
            self.now.entry(at).or_insert(i);
            return;
        }
        if t.steps.len() == sent {
            t.old.clear();
            return;
        }
        // made here and deleted: only the deletion did not happen
        let made = gone && t.folder && t.stored().is_none() && t.steps.len() > sent + 1;
        let undone = t.steps.split_off(if made { t.steps.len() - 1 } else { sent });
        t.unsure = None;
        undone.iter().for_each(|s| {
            self.step.remove(&s.of);
        });
        let mut apart = vec![];
        // with its folder, where that is by now
        let along = self.things[i].stored().and_then(|(s, _)| Some(self.things[s.under?].now.join(&s.place.path)));
        if let Some(at) = along.or_else(|| self.stands(i, 0)) {
            // what was put in it here does not go into another space with it
            if at.space != self.things[i].now.space {
                apart = self.apart(i);
            }
            // of two folders joined, the one moved here is asked first
            let there = self.now.get(&at).copied().filter(|j| *j != i);
            self.go(i, &at);
            self.now.extend(there.map(|j| (at, j)));
        }
        for j in 0..self.things.len() {
            let r = &mut self.things[j];
            if !gone && r.sent < r.steps.len() && r.steps.last().is_some_and(|s| s.by.is_some_and(|(k, n)| k == i && n >= sent)) {
                let seq = r.steps.pop().map_or(0, |s| {
                    self.step.remove(&s.of);
                    s.of.seq
                });
                // back where it was then, if its folder went to another space
                let was = self.end(j).cloned().and_then(|s| self.then(&s, seq, 0));
                let r = &mut self.things[j];
                if let (Some(p), Some(s)) = (was.filter(|p| p.space != r.now.space), r.steps[r.sent..].last_mut()) {
                    s.spot = Some(Spot { under: None, place: p.clone() });
                    r.now = p;
                }
                let at = self.things[j].now.clone();
                self.now.entry(at).or_insert(j);
            }
        }
        for j in apart {
            let spot = self.spot(&self.things[j].now);
            if let Some(s) = self.things[j].steps.last_mut() {
                s.spot = Some(spot);
            }
        }
    }

    // what a place was called before an entry
    fn then(&self, s: &Spot, seq: u64, deep: usize) -> Option<Place> {
        let Some(a) = s.under else { return Some(s.place.clone()) };
        let t = self.things.get(a).filter(|_| deep <= self.things.len())?;
        let at = t.steps.iter().rev().filter(|x| x.of.seq < seq).find_map(|x| x.spot.as_ref()).or(t.base.as_ref().map(|b| &b.0))?;
        Some(self.then(at, seq, deep + 1)?.join(&s.place.path))
    }

    // what is not sent and ends in a folder ends at its place without it
    fn apart(&mut self, i: usize) -> Vec<usize> {
        let mut out = vec![];
        for (j, t) in self.things.iter_mut().enumerate() {
            let now = t.now.clone();
            let last = t.steps[t.sent..].last_mut().and_then(|s| s.spot.as_mut());
            if let Some(s) = last.filter(|s| s.under == Some(i)) {
                *s = Spot { under: None, place: now };
                out.push(j);
            }
        }
        out
    }

    // whether a thing is in a folder, or in one in it
    fn inside(&self, j: usize, folder: usize) -> bool {
        let mut at = self.end(j).and_then(|s| s.under);
        for _ in 0..self.things.len() {
            match at {
                Some(a) if a == folder => return true,
                Some(a) => at = self.end(a).and_then(|s| s.under),
                None => return false,
            }
        }
        false
    }

    // from here on it stands at `to`, with everything in it
    fn go(&mut self, i: usize, to: &Place) {
        let from = self.things[i].now.clone();
        if self.now.get(&from) == Some(&i) {
            self.now.remove(&from);
        }
        if self.things[i].folder {
            for j in 0..self.things.len() {
                let Some(p) = self.things[j].now.below(&from).map(|rest| to.join(rest)).filter(|_| self.inside(j, i)) else { continue };
                if self.now.get(&self.things[j].now) == Some(&j) {
                    self.now.remove(&self.things[j].now);
                    self.now.insert(p.clone(), j);
                }
                self.things[j].now = p;
            }
        }
        self.things[i].now = to.clone();
        self.now.insert(to.clone(), i);
    }

    // whether a call whose answer was never written down was done
    fn ask(&mut self, of: Of, id: Option<(u64, u64)>, what: Option<&Ident>, tree: &dyn Tree, answered: bool, clears: bool) {
        let Some(&(i, n)) = self.step.get(&of) else { return };
        if self.things[i].sent > n {
            // a clearing: in a space the same bytes may be another member's
            // by now
            let old = std::mem::take(&mut self.things[i].old);
            if !clears || old.is_empty() {
                self.things[i].old = old;
                return;
            }
            let (own, theirs): (Vec<_>, Vec<_>) = old.into_iter().partition(|(s, _)| self.place(s, 0).is_some_and(|p| p.space.is_none()));
            if theirs.iter().any(|(s, was)| self.place(s, 0).is_some_and(|p| tree.still(&p, was))) {
                self.left.push(of);
            }
            self.found.push(Action::Cleared { of, whole: own.is_empty() });
            self.things[i].old = own;
            return;
        }
        let t = &self.things[i];
        if t.steps[n].spot.is_none() {
            return;
        }
        let ours = what.cloned().unwrap_or_else(|| t.what());
        // a folder still where it was has not moved, or not all of it (one's
        // own folders go whole, in one commit, and by their version)
        let stored = t.stored().and_then(|s| self.place(&s.0, 0));
        let another = |p: &Place| self.now.get(p).is_some_and(|j| *j != i && self.things[*j].sent > 0 && self.things[*j].sent == self.things[*j].steps.len())
            || (0..self.things.len()).any(|j| j != i && self.things[j].landed.is_some() && !self.things[j].gone() && self.things[j].now.below(p).is_some() && self.stands(j, 0).as_ref() == Some(&self.things[j].now));
        let whole = !t.folder || stored.as_ref().is_none_or(|p| (id.is_some() && p.space.is_none()) || tree.at(p) != Ident::Folder || another(p));
        let went = match tree.sent(id, &t.now, &ours) {
            // whose folder it is does not matter
            Went::Unknown if t.folder && tree.at(&t.now) == Ident::Folder => Went::As(t.now.clone(), Ident::Folder),
            w => w,
        };
        match went {
            // it is another one of ours, or what it was to go over is there
            Went::As(at, _) if id.is_none() && self.not_ours(i, &at, tree) => {}
            Went::As(at, ident) if whole => {
                let mut old = t.old.iter().chain(t.stored()).filter_map(|(s, was)| Some((self.met(i, s, self.place(s, 0), was, tree)?, was)));
                let left = t.folder || old.all(|(p, was)| at == p || !tree.still(&p, was));
                let landed = Some((at, ident));
                self.sent(i, n, landed.clone(), left);
                self.found.push(Action::Retired { of, landed, left });
            }
            // something is there: ours goes beside it at worst. Nothing is:
            // never done, or taken off since
            Went::Unknown => {
                let there = stored.is_some_and(|p| t.stored().is_some_and(|s| tree.still(&p, &s.1)));
                let asked = !answered && tree.at(&t.now) == Ident::Nothing && !there;
                let again = asked && !t.twice && id.is_none() && !t.folder && t.sent == 0 && t.base.is_none();
                let t = &mut self.things[i];
                t.again = again;
                t.unsure = (asked && !again).then_some(of.seq);
            }
            _ => {}
        }
    }

    fn not_ours(&self, i: usize, at: &Place, tree: &dyn Tree) -> bool {
        let t = &self.things[i];
        if t.folder {
            // one that is to leave it, and this one never was elsewhere
            return t.stored().is_none() && (0..self.things.len()).any(|j| j != i && self.things[j].folder && self.things[j].now != *at && self.things[j].sent < self.things[j].steps.len() && self.things[j].stored().is_some() && self.stands(j, 0).as_ref() == Some(at));
        }
        let theirs = (0..self.things.len()).any(|j| j != i && !self.things[j].gone() && self.things[j].landed.as_ref().is_some_and(|l| self.stands(j, 0).as_ref() == Some(at) && tree.still(at, &l.1)));
        let base = t.stored().is_some_and(|s| self.place(&s.0, 0).as_ref() == Some(&t.now) && tree.still(&t.now, &s.1));
        *at != t.now && (theirs || base)
    }

    // sent as far as step `n`
    fn sent(&mut self, i: usize, n: usize, landed: Option<(Place, Ident)>, left: bool) {
        let Some(spot) = self.things[i].steps.get(n).map(|s| s.spot.clone()) else { return };
        let whole = landed.clone();
        let landed = landed.zip(spot).map(|((at, ident), mut spot)| {
            // the store may have put it beside, under another name
            spot.place = match spot.place.parent() {
                Some(p) => p.join(at.name()),
                None => Place { path: at.name().to_string(), ..spot.place },
            };
            (spot, ident)
        });
        let t = &mut self.things[i];
        if left {
            t.old.clear();
        } else {
            t.old.extend(t.stored().cloned());
        }
        (t.sent, t.unsure) = (n + 1, None);
        t.landed = landed.clone();
        let folder = t.folder;
        if let Some((at, ident)) = whole {
            // there already, its folder not yet
            let there = landed.as_ref().and_then(|l| self.place(&l.0, 0));
            if there.as_ref() != Some(&at) {
                self.things[i].landed = Some((Spot { under: None, place: at.clone() }, ident));
            }
            for s in self.things.iter_mut().filter(|_| folder).filter_map(|t| Some(&mut t.landed.as_mut()?.0)) {
                if let Some(rest) = s.place.below(&at).filter(|_| s.under.is_none()).map(str::to_string) {
                    *s = Spot { under: Some(i), place: Place { space: at.space.clone(), path: rest } };
                }
            }
        }
        let t = &mut self.things[i];
        if let Some((spot, _)) = landed.filter(|_| n + 1 == t.steps.len()) {
            let to = t.now.parent().map_or(spot.place.clone(), |p| p.join(spot.place.name()));
            t.steps[n].spot = Some(spot);
            if to != t.now {
                self.go(i, &to);
            }
        }
    }
}

fn fold(entries: &[Entry], missing: bool, tree: &dyn Tree) -> Fold {
    let mut f = Fold::default();
    let mut entries: Vec<&Entry> = entries.iter().collect();
    entries.sort_by_key(|e| e.seq);
    entries.dedup_by_key(|e| e.seq);
    let (mut asked, mut go, mut back) = (BTreeSet::<u64>::new(), BTreeSet::<u64>::new(), BTreeSet::<u64>::new());
    let (mut retired, mut landings) = (BTreeMap::new(), BTreeMap::new());
    // the last word on each call
    let mut sending = BTreeMap::new();
    for e in &entries {
        match &e.action {
            Action::Held { seqs } => asked.extend(seqs),
            Action::Answered { seqs, put_back: true } => back.extend(seqs),
            Action::Answered { seqs, put_back: false } => go.extend(seqs),
            Action::Retired { of, landed, .. } => {
                retired.insert(*of, e.seq);
                landings.extend(landed.clone().map(|l| (*of, l.1)));
            }
            Action::Sending { of, .. } => {
                sending.insert(*of, e.seq);
            }
            Action::Unsent { of, .. } | Action::Cleared { of, .. } => {
                sending.remove(of);
            }
            _ => {}
        }
    }
    let mut open = vec![];
    for e in entries {
        let seq = e.seq;
        if back.contains(&seq) {
            continue;
        }
        let held = |guarded: bool| !go.contains(&seq) && (guarded || missing || asked.contains(&seq));
        match &e.action {
            Action::Made { at } => {
                f.now.remove(at);
                let i = f.add(Thing::new(true, None, at));
                f.record(i, seq, 0, Some(at), None, false);
                // made for what is in it already
                let spot = f.spot(at);
                for t in f.things.iter_mut().filter(|t| t.now.below(at).is_some() && !t.gone()) {
                    if let Some(s) = t.steps.last_mut().and_then(|s| s.spot.as_mut()).filter(|s| s.under == spot.under) {
                        if let Some(rest) = s.place.below(&spot.place).map(str::to_string) {
                            *s = Spot { under: Some(i), place: Place { space: s.place.space.clone(), path: rest } };
                        }
                    }
                }
            }
            Action::Wrote { at, scratch, base, .. } => {
                let i = f.meet(at, base, tree).unwrap_or_else(|| f.add(Thing::new(false, None, at)));
                f.record(i, seq, 0, Some(at), Some(*scratch), false);
            }
            Action::Moved { from, to, met_from, met_to } => {
                let Some(i) = f.meet(from, met_from, tree) else { continue };
                let joined = f.joined(i);
                let over = f.meet(to, met_to, tree).filter(|o| *o != i);
                if let Some(o) = over {
                    let by = Some((i, f.things[i].steps.len()));
                    let more = f.joined(o);
                    f.now.remove(to);
                    for (k, o) in [o].into_iter().chain(more).enumerate() {
                        f.record(o, seq, if k == 0 { 1 } else { 127 + k as u8 }, None, None, held(false));
                        f.things[o].steps.last_mut().unwrap().by = by;
                    }
                }
                f.go(i, to);
                f.record(i, seq, 0, Some(to), None, held(false));
                for (k, j) in joined.into_iter().enumerate() {
                    f.go(j, to);
                    f.record(j, seq, 2 + k as u8, Some(to), None, held(false));
                }
                f.now.insert(to.clone(), i);
            }
            Action::Deleted { at, met, guarded } => {
                let Some(i) = f.meet(at, met, tree) else { continue };
                let joined = f.joined(i);
                f.now.remove(at);
                f.record(i, seq, 0, None, None, held(*guarded));
                for (k, j) in joined.into_iter().enumerate() {
                    f.record(j, seq, 2 + k as u8, None, None, held(*guarded));
                }
            }
            Action::Retired { of, landed, left } => {
                if let Some(&(i, n)) = f.step.get(of) {
                    f.sent(i, n, landed.clone(), *left);
                }
            }
            Action::Sending { of, id, what } if retired.get(of).is_none_or(|r| *r < seq) && sending.get(of) == Some(&seq) => {
                open.push((*of, *id, what));
                f.ask(*of, *id, Some(what), tree, go.contains(&of.seq), retired.contains_key(of));
            }
            Action::Sending { of, .. } => {
                if let Some(&(i, _)) = f.step.get(of) {
                    f.things[i].will = landings.get(of).filter(|_| !f.things[i].folder).cloned();
                }
            }
            Action::Unsent { of, unsure: true } => {
                if let Some(&(i, _)) = f.step.get(of) {
                    f.things[i].twice = true;
                }
            }
            Action::Cleared { of, whole } => {
                if let Some(&(i, _)) = f.step.get(of) {
                    let own: Vec<bool> = f.things[i].old.iter().map(|(s, _)| !whole && f.place(s, 0).is_some_and(|p| p.space.is_none())).collect();
                    let mut own = own.into_iter();
                    f.things[i].old.retain(|_| own.next() == Some(true));
                }
            }
            Action::Settled { at, dropped } => {
                for of in dropped {
                    if let Some(&(i, _)) = f.step.get(of) {
                        f.forget(i);
                    }
                }
                for (of, to) in at {
                    let Some(&(i, n)) = f.step.get(of) else { continue };
                    f.go(i, to);
                    let spot = f.spot(to);
                    f.things[i].steps[n].spot = Some(spot);
                }
            }
            _ => {}
        }
    }
    // a folder that took the place of another one is known only now
    for (of, id, what) in open.into_iter().filter(|(of, ..)| !retired.contains_key(of)) {
        f.ask(of, id, Some(what), tree, go.contains(&of.seq), false);
        // not done: its id goes to another call
        if f.step.get(&of).is_some_and(|(i, n)| f.things[*i].sent <= *n && f.things[*i].unsure.is_none()) {
            let unsure = f.things[f.step[&of].0].again;
            f.found.push(Action::Unsent { of, unsure });
        }
    }
    // a folder made here that is there: the same one from now on
    for i in 0..f.things.len() {
        let t = &f.things[i];
        if let Some(s) = t.steps.last().filter(|_| t.folder && t.sent == 0 && t.base.is_none() && !t.gone()) {
            f.ask(s.of, None, None, tree, true, false);
        }
    }
    for t in &mut f.things {
        t.ask = t.steps.last().is_some_and(|s| (missing || asked.contains(&s.of.seq)) && !go.contains(&s.of.seq));
    }
    f
}

/// The entries folded and applied to the tree once: what leaves its place is
/// lifted, then everything is put where it ends. A place that holds something
/// else than was met there keeps it, and ours goes beside it. `missing`: some
/// entries are lost, so deletes and moves wait for an answer. `only`: which
/// changes (by their last entry), for the sender, which sends some at a time
pub fn replay(entries: &[Entry], missing: bool, tree: &mut dyn Tree, only: &dyn Fn(Of) -> bool) -> Replayed {
    let mut f = fold(entries, missing, tree);
    let n = f.things.len();
    // where the store has each thing now
    let stands: Vec<Option<Place>> = (0..n)
        .map(|i| {
            let (t, p) = (&f.things[i], f.stands(i, 0));
            match t.stored().filter(|_| t.sent == 0) {
                Some((s, was)) => f.met(i, s, p, was, tree),
                None => p,
            }
        })
        .collect();
    let old: Vec<Vec<(Place, Ident)>> = (0..n).map(|i| f.things[i].old.iter().filter_map(|(s, was)| Some((f.met(i, s, f.place(s, 0), was, tree)?, was.clone()))).collect()).collect();
    let holds = |f: &Fold, tree: &dyn Tree, i: usize| match (&stands[i], f.things[i].stored()) {
        (Some(p), Some((_, ident))) => tree.still(p, ident) && tree.writable(p.space.as_deref()),
        _ => false,
    };
    let mut out = Replayed { dropped: std::mem::take(&mut f.left), ..Default::default() };
    let (mut at, mut dropped): (Vec<(Of, Place)>, Vec<Of>) = Default::default();
    // a move or a delete of something that is not there any more as it was
    // met is dropped, and what it went over stays
    let mut todo: Vec<usize> = (0..n).collect();
    while let Some(i) = todo.pop() {
        let t = &f.things[i];
        if t.sent == t.steps.len() || (t.bytes().is_some() && !t.gone()) || t.stored().is_none() {
            continue;
        }
        let refused = !t.gone() && !tree.writable(t.now.space.as_deref()) && stands[i].as_ref().is_some_and(|p| p.space != t.now.space);
        let (end, of) = (t.steps.len() - 1, t.steps[t.steps.len() - 1].of);
        // gone already, as it was to be, or something else of ours is there
        let other = |p: &Place| (0..n).any(|j| j != i && (t.folder || f.things[j].folder || t.steps[end].by.is_some_and(|b| b.0 == j)) && f.things[j].landed.as_ref().is_some_and(|l| tree.still(p, &l.1)) && stands[j].as_ref() == Some(p));
        if t.gone() && stands[i].as_ref().is_none_or(|p| tree.at(p) == Ident::Nothing || other(p)) {
            let left = t.old.is_empty();
            f.sent(i, end, None, left);
            f.found.push(Action::Retired { of, landed: None, left });
            continue;
        }
        // bytes deleted here and not answered for may still be asked back
        let asked = t.gone() && t.held() && t.bytes().is_some();
        let holds = holds(&f, tree, i);
        if (holds && !refused) || asked {
            out.dropped.extend((!holds).then_some(of));
            continue;
        }
        out.dropped.push(of);
        dropped.push(of);
        f.forget(i);
        // what was to go with it does not
        todo = (0..n).collect();
    }
    let last = |i: usize| f.things[i].steps.last().map(|s| s.of);
    let live: Vec<bool> = f.things.iter().map(|t| (t.sent < t.steps.len() || !t.old.is_empty()) && t.steps.last().is_some_and(|s| only(s.of))).collect();
    let gone: Vec<bool> = f.things.iter().map(Thing::gone).collect();
    let same: Vec<bool> = (0..n).map(|i| !gone[i] && f.things[i].stored().map(|s| &s.0) == f.end(i)).collect();

    // what goes along with its folder onto something that is there
    let taken = |i: usize, rest: &str| tree.at(&f.things[i].now.join(rest)) != Ident::Nothing;
    let onto: BTreeSet<(usize, usize)> = (0..n)
        .filter(|i| live[*i] && !gone[*i] && !same[*i] && f.things[*i].folder)
        .flat_map(|i| (0..n).map(move |j| (i, j)))
        .filter(|(i, j)| i != j && live[*j] && f.things[*j].sent < f.things[*j].steps.len() && stands[*i].as_ref().zip(stands[*j].as_ref()).and_then(|(d, p)| p.below(d)).is_some_and(|rest| taken(*i, rest)))
        .collect();

    let mut clear: Vec<Vec<Place>> = vec![vec![]; n];
    // the deepest first, so nothing is lifted along with its folder that
    // does not go with it
    let mut order: Vec<usize> = (0..n).filter(|i| live[*i]).collect();
    order.sort_by_key(|i| (std::cmp::Reverse(stands[*i].as_ref().map_or(0, |p| p.path.matches('/').count())), *i));
    for &i in &order {
        let t = &f.things[i];
        let mut cleared = false;
        let mut kept = false;
        for (p, was) in &old[i] {
            if Some(p) == stands[i].as_ref() || *was == Ident::Folder || !tree.still(p, was) {
                continue;
            }
            // cleared only while what was put elsewhere is there
            let landed = t.sent < t.steps.len() || t.gone() || t.stored().is_some_and(|s| stands[i].iter().chain([&t.now]).any(|p| tree.still(p, &s.1)));
            if landed && tree.writable(p.space.as_deref()) {
                tree.delete(p, t.held());
                clear[i].push(p.clone());
                cleared = true;
            } else {
                kept = true;
            }
        }
        if kept {
            // it stays there too, and is said
            out.dropped.extend(last(i));
            dropped.extend(last(i).filter(|_| t.sent == t.steps.len() && !cleared));
        }
    }
    let mut lifted = vec![false; n];
    for &i in &order {
        let t = &f.things[i];
        // a file written over goes to its place by itself, not with its folder
        let alone = t.bytes().is_some() && (0..n).any(|j| live[j] && !gone[j] && !same[j] && f.inside(i, j));
        if (same[i] && !alone) || t.sent == t.steps.len() || !holds(&f, tree, i) {
            // it may not be taken from where it is stored: said
            if !same[i] && stands[i].as_ref().is_some_and(|p| !tree.writable(p.space.as_deref()) && t.stored().is_some_and(|s| tree.still(p, &s.1))) {
                out.dropped.extend(last(i));
            }
            continue;
        }
        let Some(p) = &stands[i] else { continue };
        if !gone[i] {
            tree.lift(p, i, t.held());
            lifted[i] = true;
        } else if !t.folder || tree.empty(p) {
            tree.delete(p, t.held());
        } else {
            // something of another device is in it
            out.dropped.extend(last(i));
            dropped.extend(last(i));
        }
    }

    let mut put = Put { f: &f, live: &live, gone: &gone, same: &same, lifted: &lifted, stands: &stands, ends: vec![None; n], done: vec![false; n], beside: vec![], made: vec![] };
    let mut order: Vec<usize> = (0..n).filter(|i| live[*i] && !gone[*i]).collect();
    order.sort_by_key(|i| last(*i));
    for i in order {
        put.end(i, tree);
    }
    let (ends, beside, mut made) = (put.ends, put.beside, put.made);
    // a folder deleted that got something back: it is there again
    for i in (0..n).filter(|i| live[*i] || f.things[*i].sent == f.things[*i].steps.len()) {
        let t = &f.things[i];
        let there = || ends[i].as_ref().or(stands[i].as_ref()).is_some_and(|p| tree.at(p) == Ident::Folder && !(0..n).any(|j| j != i && f.things[j].folder && !gone[j] && ends[j].as_ref().or(stands[j].as_ref()) == Some(p)));
        if gone[i] && t.folder && !t.held() && there() {
            dropped.extend(last(i).filter(|of| !dropped.contains(of)));
            made.retain(|p| ends[i].as_ref().or(stands[i].as_ref()) != Some(p));
        }
    }

    out.settled = std::mem::take(&mut f.found);
    // told top down: a folder that landed beside takes what is in it along
    let mut told = Fold { things: f.things.clone(), now: f.now.clone(), ..Default::default() };
    let mut order: Vec<usize> = (0..n).filter(|i| live[*i]).collect();
    order.sort_by_key(|i| (f.things[*i].now.path.matches('/').count(), *i));
    for i in order {
        let t = &f.things[i];
        let Some(of) = last(i) else { continue };
        if let Some(end) = &ends[i] {
            if !gone[i] && told.things[i].now != *end {
                told.go(i, end);
                at.push((of, end.clone()));
            }
        }
        if t.held() {
            out.held.extend(t.steps.last().filter(|_| t.ask && !t.old.is_empty()).map(|s| s.of.seq));
            out.held.extend(t.steps[t.sent..].iter().filter(|s| s.held).map(|s| s.of.seq));
            out.held.extend(t.unsure.filter(|_| !t.gone()));
        }
        let mut after = Vec::new();
        for j in (0..n).filter(|j| *j != i && live[*j]) {
            let left = || old[j].iter().map(|o| &o.0).chain(stands[j].as_ref().filter(|_| !same[j] && f.things[j].sent < f.things[j].steps.len()));
            let place = f.things[j].stored().filter(|_| !same[j]).map(|s| &s.0);
            let on = |p: &Place| ends[i].as_ref().is_some_and(|e| e == p || (!f.things[j].folder && e.below(p).is_some()));
            // put where a folder is that is about to go
            let goes = !gone[i] && !same[j] && !gone[j] && f.things[j].folder && !f.inside(i, j) && stands[j].as_ref().is_some_and(|d| ends[i].as_ref().is_some_and(|e| e.below(d).is_some()));
            let holds_place = !gone[i] && (left().any(on) || (place.is_some() && place == f.end(i)));
            let folder = f.inside(i, j);
            // a folder goes after everything that leaves it
            let leaves = gone[i] && t.folder && stands[i].as_ref().is_some_and(|d| left().any(|p| p.below(d).is_some()));
            // nothing deleted or moved out goes along to where a folder goes
            let along = !gone[i] && t.folder && !same[i] && stands[i].as_ref().is_some_and(|d| left().filter_map(|p| p.below(d)).any(|rest| gone[j] || !f.inside(j, i) || ends[i].as_ref().is_some_and(|e| tree.at(&e.join(rest)) != Ident::Nothing)));
            if onto.contains(&(i, j)) || goes || holds_place || folder || leaves || along {
                after.extend(last(j));
            }
        }
        out.changes.push(Change { of, from: stands[i].clone(), to: ends[i].clone().filter(|_| !gone[i]), what: t.what(), held: t.held(), sent: t.sent == t.steps.len(), clear: clear[i].clone(), after });
    }
    if !at.is_empty() || !dropped.is_empty() {
        out.settled.push(Action::Settled { at, dropped });
    }
    out.settled.extend(beside.into_iter().map(|(met_from, from, to)| Action::Moved { from, to, met_from, met_to: Ident::Nothing }));
    out.settled.extend(made.into_iter().map(|at| Action::Made { at }));
    // every one: which of them still matter shows only once all is known
    let answered: BTreeSet<u64> = entries.iter().filter_map(|e| if let Action::Answered { seqs, .. } = &e.action { Some(seqs) } else { None }).flatten().copied().collect();
    let asked: Vec<u64> = entries.iter().filter(|e| matches!(e.action, Action::Moved { .. } | Action::Deleted { .. }) && !answered.contains(&e.seq)).map(|e| e.seq).collect();
    if missing && !asked.is_empty() {
        out.settled.push(Action::Held { seqs: asked });
    }
    out
}

impl Fold {
    fn end(&self, i: usize) -> Option<&Spot> {
        self.things[i].steps.iter().rev().find_map(|s| s.spot.as_ref()).or(self.things[i].base.as_ref().map(|b| &b.0))
    }

    fn place(&self, s: &Spot, deep: usize) -> Option<Place> {
        if deep > self.things.len() {
            return None;
        }
        match s.under {
            None => Some(s.place.clone()),
            Some(a) => {
                // a folder that is gone: where it was
                let was = || self.place(self.end(a).filter(|_| self.things[a].sent > 0)?, deep + 1);
                Some(self.stands(a, deep + 1).or_else(was)?.join(&s.place.path))
            }
        }
    }

    // two folders of one name, joined: what was met in one may be in the
    // other
    fn met(&self, i: usize, s: &Spot, p: Option<Place>, was: &Ident, tree: &dyn Tree) -> Option<Place> {
        let t = &self.things[i];
        let met = &t.met;
        let first = s.under.is_some() && t.base.as_ref().is_some_and(|b| b.0 == *s);
        let other = first && p.as_ref().is_none_or(|p| !tree.still(p, was)) && tree.still(met, was);
        if other { Some(met.clone()) } else { p }
    }

    fn stands(&self, i: usize, deep: usize) -> Option<Place> {
        let t = &self.things[i];
        if deep > self.things.len() {
            return None;
        }
        match t.stored() {
            Some((s, _)) => self.place(s, deep),
            // a folder not sent: another device may have made it as well
            None if t.folder && t.sent == 0 => self.place(t.steps.first()?.spot.as_ref()?, deep),
            None => None,
        }
    }
}

struct Put<'a> {
    f: &'a Fold,
    live: &'a [bool],
    gone: &'a [bool],
    same: &'a [bool],
    lifted: &'a [bool],
    stands: &'a [Option<Place>],
    ends: Vec<Option<Place>>,
    done: Vec<bool>,
    beside: Vec<(Ident, Place, Place)>,
    // folders that are there again for what is in them
    made: Vec<Place>,
}

impl Put<'_> {
    // where a thing ends, put there first when it is to be
    fn end(&mut self, i: usize, tree: &mut dyn Tree) -> Option<Place> {
        if self.done[i] {
            return self.ends[i].clone();
        }
        self.done[i] = true;
        let t = &self.f.things[i];
        let to = match (self.live[i], self.gone[i]) {
            (true, true) if t.stored().is_some() => self.stands[i].clone(),
            // deleted before it was ever stored: where it was last
            (true, _) => self.f.end(i).cloned().and_then(|s| self.at(&s, tree)),
            (false, _) => match t.stored().map(|s| s.0.clone()) {
                Some(s) => self.at(&s, tree),
                None => self.stands[i].clone(),
            },
        };
        let mut to = to.unwrap_or_else(|| t.now.clone());
        if self.live[i] && !self.gone[i] && t.sent < t.steps.len() {
            to = self.put(i, to, tree);
        }
        self.ends[i] = Some(to.clone());
        Some(to)
    }

    fn at(&mut self, s: &Spot, tree: &mut dyn Tree) -> Option<Place> {
        match s.under {
            None => Some(s.place.clone()),
            Some(a) => Some(self.end(a, tree)?.join(&s.place.path)),
        }
    }

    fn put(&mut self, i: usize, to: Place, tree: &mut dyn Tree) -> Place {
        let t = &self.f.things[i];
        let held = t.held();
        let mut to = to;
        // written, and its last place may not be written now: where it was
        // since it was written, if that may
        if t.bytes().is_some() && !tree.writable(to.space.as_deref()) {
            let since = t.steps.iter().rposition(|s| s.scratch.is_some()).unwrap_or(0);
            for s in t.steps[since..].iter().rev().filter_map(|s| s.spot.clone()) {
                if let Some(p) = self.at(&s, tree).filter(|p| tree.writable(p.space.as_deref())) {
                    to = p;
                    break;
                }
            }
        }
        // a file where one of its folders was
        let mut dir = to.parent();
        let mut above = Vec::new();
        while let Some(d) = dir {
            dir = d.parent();
            above.push(d);
        }
        for d in above.iter().rev() {
            if !matches!(tree.at(d), Ident::Folder | Ident::Nothing) {
                let beside = tree.conflict_name(d);
                to = beside.join(to.below(d).unwrap_or_default());
                break;
            }
        }
        let mut dir = to.parent();
        while let Some(d) = dir.filter(|d| tree.at(d) == Ident::Nothing) {
            dir = d.parent();
            let known = (0..self.live.len()).any(|j| self.f.things[j].folder && !self.gone[j] && self.f.things[j].now == d);
            if !known && !self.made.contains(&d) {
                self.made.push(d);
            }
        }
        let there = tree.at(&to);
        let ours = self.same[i] && !self.lifted[i] && t.stored().is_some_and(|s| tree.still(&to, &s.1));
        if !(ours || there == Ident::Nothing || (t.folder && there == Ident::Folder)) {
            to = tree.conflict_name(&to);
        }
        if self.lifted[i] {
            self.beside.extend(tree.put(i, &to, held));
        } else if t.folder && t.stored().is_none() && tree.at(&to) == Ident::Nothing {
            tree.make(&to, held);
        }
        if let Some(n) = t.bytes() {
            tree.write(&to, n, held);
        }
        to
    }
}
