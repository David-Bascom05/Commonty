//! What the person said: who is who, one record for each person. Every word
//! of it is about a photo and a place in it, so no change of model and no
//! new grouping can lose one; and each has its time, so that of two devices'
//! the later holds, word by word.
use crate::{Photo, Place, Spot};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Something said, and when
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Said<T> {
    pub is: T,
    pub at: i64,
}

/// A person's own id: random, never made from a face
pub type Id = String;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Person {
    /// empty: spoken of, and not named
    #[serde(default)]
    pub name: Said<String>,
    #[serde(default)]
    pub hidden: Said<bool>,
    #[serde(default)]
    pub cover: Said<Option<Spot>>,
    /// the one this is the same as: two joined stay two records, so that it can be taken back
    #[serde(default)]
    pub into: Said<Option<Id>>,
    /// faces that are this person (true) or are not, by `key`
    #[serde(default)]
    pub faces: BTreeMap<String, Face>,
    /// people who are somebody else (true), however alike
    #[serde(default)]
    pub apart: BTreeMap<Id, Said<bool>>,
    /// what a later version keeps here
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Face {
    #[serde(flatten)]
    pub spot: Spot,
    pub is: bool,
    pub at: i64,
}

/// The longest name
pub const LONGEST: usize = 100;

/// A name as it is kept: one line, no more than `LONGEST` letters
pub fn named(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(LONGEST).collect()
}

/// A place to the hundredth of its photo: the same one said twice is one
fn key(s: &Spot) -> String {
    let n = |v: f32| (v.clamp(-1.0, 2.0) * 100.0).round() as i32;
    format!("{} {} {} {} {}", s.photo, n(s.place.x), n(s.place.y), n(s.place.w), n(s.place.h))
}

impl<T: Clone + PartialEq + Serialize> Said<T> {
    /// After what it takes the place of, whatever that device's clock said
    fn say(&mut self, is: T, now: i64) {
        if self.is != is {
            *self = Said { is, at: now.max(self.at.saturating_add(1)) };
        }
    }

    fn later(self, o: Said<T>) -> Said<T> {
        let weight = |s: &Said<T>| (s.at, serde_json::to_string(&s.is).unwrap_or_default());
        if weight(&o) > weight(&self) { o } else { self }
    }
}

impl Person {
    /// Two devices' records of one person. What only one of them took out since `base` (a photo that is gone) is out
    pub fn join(base: Option<&Person>, a: Person, b: Person) -> Person {
        let none = Person::default();
        let was = base.unwrap_or(&none);
        let mut out = Person {
            name: a.name.later(b.name),
            hidden: a.hidden.later(b.hidden),
            cover: a.cover.later(b.cover),
            into: a.into.later(b.into),
            faces: both(&was.faces, a.faces, b.faces, |x, y| if (y.at, y.is) > (x.at, x.is) { y } else { x }),
            apart: both(&was.apart, a.apart, b.apart, Said::later),
            other: both(&was.other.clone().into_iter().collect(), a.other.into_iter().collect(), b.other.into_iter().collect(), greater).into_iter().collect(),
        };
        // a cover of a photo that is gone is none
        if let Some(c) = &out.cover.is {
            let gone = |s: &Spot| was.cover.is.as_ref() == Some(s) && !out.faces.values().any(|f| f.spot.photo == s.photo) && was.faces.values().any(|f| f.spot.photo == s.photo);
            if gone(c) {
                out.cover.is = None;
            }
        }
        out
    }

    fn word(&mut self, spot: &Spot, is: bool, now: i64) {
        // what was said of the same face before, in a place a little beside this one, is taken back
        let at = self.faces.values().filter(|f| f.spot.photo == spot.photo && f.spot.place.same(&spot.place)).map(|f| f.at.saturating_add(1)).max().unwrap_or(now).max(now);
        self.faces.retain(|_, f| f.spot.photo != spot.photo || !f.spot.place.same(&spot.place));
        self.faces.insert(key(spot), Face { spot: spot.clone(), is, at });
    }
}

// the same whichever way round: by its text
fn greater(x: Value, y: Value) -> Value {
    let (a, b) = (x.to_string(), y.to_string());
    if b > a { y } else { x }
}

fn both<K: Ord + Clone, V: PartialEq + Clone>(was: &BTreeMap<K, V>, a: BTreeMap<K, V>, mut b: BTreeMap<K, V>, later: impl Fn(V, V) -> V) -> BTreeMap<K, V> {
    let mut out = BTreeMap::new();
    for (k, x) in a {
        match b.remove(&k) {
            Some(y) => {
                out.insert(k, if x == y { x } else { later(x, y) });
            }
            // not there any more, and not said anew since
            None if was.get(&k) == Some(&x) => {}
            None => {
                out.insert(k, x);
            }
        }
    }
    out.extend(b.into_iter().filter(|(k, y)| was.get(k) != Some(y)));
    out
}

/// All that was said
#[derive(Debug, Clone, Default, PartialEq)]
pub struct People(pub BTreeMap<Id, Person>);

/// What is said of one face
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Word {
    pub who: Option<Id>,
    pub not: Vec<Id>,
}

impl People {
    /// Who somebody is, past all that were joined. Two joined into each other by two devices are the one of lower id
    pub fn root(&self, id: &str) -> Id {
        let (mut seen, mut at) = (vec![id.to_string()], id.to_string());
        while let Some(to) = self.0.get(&at).and_then(|p| p.into.is.clone()).filter(|to| self.0.contains_key(to)) {
            if let Some(i) = seen.iter().position(|s| *s == to) {
                return seen[i..].iter().min().cloned().unwrap_or(to);
            }
            seen.push(to.clone());
            at = to;
        }
        at
    }

    /// Everybody, by who they are in the end: each with all the records that are that person, its own first
    pub fn all(&self) -> BTreeMap<Id, Vec<&Person>> {
        let mut out: BTreeMap<Id, Vec<&Person>> = BTreeMap::new();
        for (id, p) in &self.0 {
            let root = self.root(id);
            let to = out.entry(root.clone()).or_default();
            if root == *id { to.insert(0, p) } else { to.push(p) }
        }
        out
    }

    /// The name: its own, or else the one last given among those joined into it
    pub fn name(&self, id: &str) -> String {
        let root = self.root(id);
        let own = self.0.get(&root).map(|p| p.name.is.clone()).unwrap_or_default();
        if !own.is_empty() {
            return own;
        }
        self.0.iter().filter(|(i, p)| !p.name.is.is_empty() && self.root(i) == root).max_by_key(|(_, p)| p.name.at).map(|(_, p)| p.name.is.clone()).unwrap_or_default()
    }

    /// Hidden, if any of those joined is
    pub fn hidden(&self, id: &str) -> bool {
        let root = self.root(id);
        self.0.iter().any(|(i, p)| p.hidden.is && self.root(i) == root)
    }

    pub fn cover(&self, id: &str) -> Option<Spot> {
        let root = self.root(id);
        self.0.iter().filter(|(i, p)| p.cover.is.is_some() && self.root(i) == root).max_by_key(|(_, p)| p.cover.at).and_then(|(_, p)| p.cover.is.clone())
    }

    /// Who the user said are two, the lower id first
    pub fn apart(&self) -> BTreeSet<(Id, Id)> {
        let mut out = BTreeSet::new();
        for (a, p) in &self.0 {
            for (b, s) in &p.apart {
                // the other's record may say otherwise, later
                let back = self.0.get(b).and_then(|q| q.apart.get(a));
                let is = back.filter(|o| o.at > s.at).map_or(s.is, |o| o.is);
                let (a, b) = (self.root(a), self.root(b));
                if is && a != b {
                    out.insert(if a < b { (a, b) } else { (b, a) });
                }
            }
        }
        out
    }

    /// What was said of the faces in a photo that lie in these places. Each word goes to the face it fits best, one face
    /// each, so two close together do not take each other's; and what fits none is given back: the person is in the
    /// photo all the same, though this model does not see it
    pub fn words(&self, photo: &Photo, places: &[Place]) -> (Vec<Word>, Vec<Id>) {
        let mut out = vec![Word::default(); places.len()];
        let mut is: Vec<(Id, &Face)> = Vec::new();
        for (id, p) in &self.0 {
            for f in p.faces.values().filter(|f| f.spot.photo == *photo) {
                is.push((self.root(id), f));
            }
        }
        let fits = |f: &Face| {
            let best = places.iter().enumerate().map(|(i, p)| (p.shared(&f.spot.place), i)).max_by(|a, b| a.0.total_cmp(&b.0));
            best.filter(|(_, i)| places[*i].same(&f.spot.place)).map(|(_, i)| i)
        };
        // the last word of each face holds
        is.sort_by(|a, b| b.1.at.cmp(&a.1.at).then(a.0.cmp(&b.0)));
        let mut lost: Vec<(Id, &Face)> = Vec::new();
        for (who, f) in is {
            match fits(f) {
                Some(i) => {
                    let w = &mut out[i];
                    if f.is && w.who.is_none() && !w.not.contains(&who) {
                        w.who = Some(who);
                    } else if !f.is && w.who.as_ref() != Some(&who) && !w.not.contains(&who) {
                        w.not.push(who);
                    }
                }
                None => {
                    let said = lost.iter().any(|(_, o)| o.spot.place.same(&f.spot.place) && (o.is || !f.is));
                    let denied = lost.iter().any(|(w, o)| *w == who && !o.is && o.spot.place.same(&f.spot.place));
                    if !said && !denied { lost.push((who, f)) }
                }
            }
        }
        let mut who: Vec<Id> = lost.into_iter().filter(|(_, f)| f.is).map(|(w, _)| w).collect();
        who.retain(|w| !out.iter().any(|o| o.who.as_ref() == Some(w)));
        who.sort();
        who.dedup();
        (out, who)
    }

    /// These faces are `id`, a new person where there is none of that id
    pub fn is(&mut self, id: &str, faces: &[Spot], now: i64) {
        let p = self.0.entry(id.into()).or_default();
        faces.iter().for_each(|f| p.word(f, true, now));
    }

    /// These faces are not `id`, whatever was said before and of whichever record that is the same person
    pub fn is_not(&mut self, id: &str, faces: &[Spot], now: i64) {
        let root = self.root(id);
        let of: Vec<Id> = self.0.keys().filter(|i| self.root(i) == root).cloned().collect();
        for p in self.0.iter_mut().filter(|(i, _)| of.contains(i)).map(|(_, p)| p) {
            for f in faces {
                p.word(f, false, now);
            }
        }
    }

    pub fn rename(&mut self, id: &str, name: &str, now: i64) -> Result<(), String> {
        self.0.get_mut(&self.root(id)).ok_or(NOBODY)?.name.say(named(name), now);
        Ok(())
    }

    /// Hidden or shown, with all that were joined into it
    pub fn hide_person(&mut self, id: &str, hidden: bool, now: i64) -> Result<(), String> {
        let root = self.root(id);
        let of: Vec<Id> = self.0.keys().filter(|i| self.root(i) == root).cloned().collect();
        if of.is_empty() {
            return Err(NOBODY.into());
        }
        for (i, p) in self.0.iter_mut().filter(|(i, _)| of.contains(i)) {
            if !hidden || *i == root {
                p.hidden.say(hidden, now);
            }
        }
        Ok(())
    }

    pub fn show_as(&mut self, id: &str, cover: Spot, now: i64) -> Result<(), String> {
        self.0.get_mut(&self.root(id)).ok_or(NOBODY)?.cover.say(Some(cover), now);
        Ok(())
    }

    /// The two are one: `one` stays, and has the other's name if it has none
    pub fn join(&mut self, one: &str, other: &str, now: i64) -> Result<(), String> {
        let (one, other) = (self.root(one), self.root(other));
        if !self.0.contains_key(&one) || !self.0.contains_key(&other) {
            return Err(NOBODY.into());
        }
        if one != other {
            for (a, b) in [(&one, &other), (&other, &one)] {
                if let Some(s) = self.0.get_mut(a).and_then(|p| p.apart.get_mut(b)) {
                    s.say(false, now);
                }
            }
            if let Some(p) = self.0.get_mut(&other) {
                p.into.say(Some(one.clone()), now);
            }
            // two devices had joined them into each other
            if let Some(p) = self.0.get_mut(&one) {
                p.into.say(None, now);
            }
        }
        Ok(())
    }

    /// Joined by mistake: `id`, the record that was joined into another, is a person again
    pub fn unjoin(&mut self, id: &str, now: i64) -> Result<(), String> {
        self.0.get_mut(id).ok_or(NOBODY)?.into.say(None, now);
        Ok(())
    }

    /// The two are two, and never asked about again
    pub fn part(&mut self, one: &str, other: &str, now: i64) -> Result<(), String> {
        let (a, b) = (self.root(one), self.root(other));
        if a == b {
            return Err("they are one person already".into());
        }
        if !self.0.contains_key(&b) {
            return Err(NOBODY.into());
        }
        self.0.get_mut(&a).ok_or(NOBODY)?.apart.entry(b).or_default().say(true, now);
        Ok(())
    }

    /// A photo is gone for good, and with it all that was said of it
    pub fn forget(&mut self, gone: &dyn Fn(&Photo) -> bool) {
        for p in self.0.values_mut() {
            p.faces.retain(|_, f| !gone(&f.spot.photo));
            if p.cover.is.as_ref().is_some_and(|c| gone(&c.photo)) {
                p.cover.is = None;
            }
        }
    }
}

const NOBODY: &str = "there is no such person";
