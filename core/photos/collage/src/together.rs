//! One collage made by several people (photos.md, Collages: the spec). Each
//! keeps a book of it: for every part, who set it last, when, and to what.
//! Books are put together in any order and any number of times with the same
//! answer, so nobody's writing ever has to replace another's: of a part two
//! people set, the later is shown; a thing one took away goes, unless
//! somebody has changed it since without that one having seen it.
use crate::change::{mend, MOST_PAGES, MOST_TILES};
use crate::model::{Collage, Page, Tile};
use commonty_photos_pieces::Piece;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// The largest book that is read.
pub const MOST_BOOK: usize = 8 << 20;
/// What the window's collage carries of the book it was drawn from.
pub const SEEN: &str = "seen";
// a part set by a clock this far ahead is not taken: it would stay the latest
const AHEAD: i64 = 86_400;
const LISTS: [&str; 3] = ["pages", "tiles", "pieces"];

type Seen = BTreeMap<String, i64>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Set { at: i64, by: String, #[serde(default)] to: Value }

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    // "title", "pages/<id>/gap", "pages/<id>/tiles/<id>/view"
    #[serde(default)]
    parts: BTreeMap<String, Set>,
    // a thing taken away: the last of each person's changes that was seen then
    #[serde(default)]
    gone: BTreeMap<String, Seen>,
}

// every part of a collage by its path; a list of things is the order of their
// ids, and each of them by its own
fn parts(c: &Collage) -> Result<BTreeMap<String, Value>, String> {
    fn walk(at: &str, v: Map<String, Value>, out: &mut BTreeMap<String, Value>) {
        for (k, v) in v {
            if v.is_null() || k.contains('/') || (at.is_empty() && (k == "changed" || k == SEEN)) { continue; }
            let path = format!("{at}{k}");
            match v {
                Value::Array(all) if LISTS.contains(&k.as_str()) => {
                    let mut order = Vec::new();
                    for x in all {
                        let Value::Object(x) = x else { continue };
                        let Some(id) = x.get("id").and_then(Value::as_str).map(str::to_string) else { continue };
                        walk(&format!("{path}/{id}/"), x, out);
                        order.push(Value::String(id));
                    }
                    out.insert(path, Value::Array(order));
                }
                v => { out.insert(path, v); }
            }
        }
    }
    // (through its text: a number is then the short one it is written as)
    let text = serde_json::to_vec(c).map_err(|e| e.to_string())?;
    let Value::Object(v) = serde_json::from_slice(&text).map_err(|e| e.to_string())? else { return Err("no collage".into()) };
    let mut out = BTreeMap::new();
    walk("", v, &mut out);
    Ok(out)
}
// the things a part belongs to, outermost first: "pages/p", "pages/p/tiles/t"
fn things(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').enumerate().filter(|(n, _)| n % 2 == 1).map(|(_, (i, _))| &path[..i])
}

impl Book {
    /// One somebody wrote, without what its clock puts past tomorrow.
    pub fn read(bytes: &[u8], now: i64) -> Result<Book, String> {
        if bytes.len() > MOST_BOOK { return Err("too large a collage".into()); }
        let mut b: Book = serde_json::from_slice(bytes).map_err(|_| "no collage".to_string())?;
        b.parts.retain(|_, s| s.at <= now.saturating_add(AHEAD));
        Ok(b)
    }
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        let b = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if b.len() > MOST_BOOK { Err("too large a collage".into()) } else { Ok(b) }
    }

    /// With everything another says.
    pub fn join(&mut self, other: &Book) {
        for (k, s) in &other.parts {
            let newer = self.parts.get(k).is_none_or(|mine| (mine.at, &mine.by, mine.to.to_string()) < (s.at, &s.by, s.to.to_string()));
            if newer { self.parts.insert(k.clone(), s.clone()); }
        }
        for (k, seen) in &other.gone {
            let mine = self.gone.entry(k.clone()).or_default();
            for (by, at) in seen { let m = mine.entry(by.clone()).or_insert(*at); *m = (*m).max(*at); }
        }
    }

    // the last change of each person in it
    fn seen(&self) -> Seen {
        let mut all = Seen::new();
        for s in self.parts.values() { let m = all.entry(s.by.clone()).or_insert(s.at); *m = (*m).max(s.at); }
        all
    }

    /// What `by` made of `was`, which came from `collage`, is in it from now
    /// on. Whether anything changed.
    pub fn set(&mut self, was: Option<&Collage>, to: &Collage, by: &str, now: i64) -> Result<bool, String> {
        to.check()?;
        let (old, new) = (was.map(parts).transpose()?.unwrap_or_default(), parts(to)?);
        let at = self.parts.values().map(|s| s.at).max().map_or(now, |last| now.max(last.saturating_add(1)));
        // what this person had before them when they took something away
        let mut seen: Seen = was.and_then(|w| w.other.get(SEEN)).and_then(|s| serde_json::from_value(s.clone()).ok()).unwrap_or_default();
        if let Some(mine) = self.seen().get(by) { seen.insert(by.into(), *mine); }
        let mut changed = false;
        for (k, v) in &new {
            if old.get(k) == Some(v) { continue; }
            self.parts.insert(k.clone(), Set { at, by: by.into(), to: v.clone() });
            changed = true;
        }
        // a thing by a name there was before has nothing of that one
        let before: std::collections::BTreeSet<&str> = old.keys().flat_map(|k| things(k)).collect();
        for k in self.parts.keys().filter(|k| !new.contains_key(*k) && things(k).last().is_some_and(|t| !before.contains(t) && new.contains_key(&format!("{t}/id")))).cloned().collect::<Vec<_>>() {
            self.parts.insert(k, Set { at, by: by.into(), to: Value::Null });
        }
        let there: std::collections::BTreeSet<&str> = new.keys().flat_map(|k| things(k)).collect();
        for k in old.keys().filter(|k| !new.contains_key(*k)) {
            changed = true;
            match things(k).find(|t| !there.contains(t)) {
                Some(t) => {
                    let mine = self.gone.entry(t.to_string()).or_default();
                    for (by, at) in &seen { let m = mine.entry(by.clone()).or_insert(*at); *m = (*m).max(*at); }
                }
                None => { self.parts.insert(k.clone(), Set { at, by: by.into(), to: Value::Null }); }
            }
        }
        Ok(changed)
    }

    /// The collage it says now. `has`: whether a photo may be shown; one that
    /// may not is left out, and there again once it may.
    pub fn collage(&self, has: &dyn Fn(&str) -> bool) -> Result<Collage, String> {
        // a thing is there if a part of it was set that whoever took it away had not seen
        let mut alive: BTreeMap<&str, bool> = BTreeMap::new();
        for (k, s) in &self.parts {
            for t in things(k) {
                let fresh = self.gone.get(t).is_none_or(|g| g.get(&s.by).is_none_or(|at| s.at > *at));
                *alive.entry(t).or_default() |= fresh;
            }
        }
        let mut top = Map::new();
        for (k, s) in self.parts.iter().filter(|(k, s)| !s.to.is_null() && things(k).all(|t| alive.get(t) == Some(&true))) {
            if !k.contains('/') && LISTS.contains(&k.as_str()) { continue; }
            put(&mut top, &k.split('/').collect::<Vec<_>>(), &s.to);
        }
        let list = |v: Option<Value>, order: &str| -> Vec<Value> {
            let Some(Value::Object(mut all)) = v else { return Vec::new() };
            let first: Vec<String> = self.parts.get(order).and_then(|s| serde_json::from_value(s.to.clone()).ok()).unwrap_or_default();
            let mut out: Vec<Value> = first.iter().filter_map(|id| all.remove(id)).collect();
            out.extend(all.into_iter().map(|(_, v)| v));
            out
        };
        let mut pages = Vec::new();
        for p in list(top.remove("pages"), "pages") {
            let Value::Object(mut p) = p else { continue };
            let Some(id) = p.get("id").and_then(Value::as_str).map(str::to_string) else { continue };
            let (tiles, pieces) = (list(p.remove("tiles"), &format!("pages/{id}/tiles")), list(p.remove("pieces"), &format!("pages/{id}/pieces")));
            p.entry("areas").or_insert_with(|| json!([]));
            // one thing that is no such thing is left out, not all of them
            let Ok(mut page) = serde_json::from_value::<Page>(Value::Object(p)) else { continue };
            page.tiles = tiles.into_iter().filter_map(|t| serde_json::from_value::<Tile>(t).ok()).filter(|t| t.check().is_ok() && t.kept.is_none() && has(&t.photo)).take(MOST_TILES).collect();
            page.pieces = pieces.into_iter().filter_map(|x| serde_json::from_value::<Piece>(x).ok()).filter(|x| x.check().is_ok()).take(500).collect();
            // the words of a template that was left
            let with = page.template.clone();
            page.pieces.retain(|x| x.by.is_none() || x.by == with);
            pages.push(page);
        }
        top.insert("pages".into(), json!([]));
        let mut c: Collage = serde_json::from_value(Value::Object(top)).map_err(|_| "no such collage")?;
        c.size.check()?;
        let aspect = c.size.aspect();
        for mut p in pages.into_iter().take(MOST_PAGES) {
            mend(&mut p, aspect);
            if p.check().is_ok() { c.pages.push(p); }
        }
        c.changed = self.parts.values().map(|s| s.at).max().unwrap_or(0);
        c.other.insert(SEEN.into(), json!(self.seen()));
        c.check()?;
        Ok(c)
    }
}

fn put(into: &mut Map<String, Value>, path: &[&str], v: &Value) {
    match path {
        [] => {}
        [k] => if !LISTS.contains(k) { into.insert((*k).into(), v.clone()); },
        [k, rest @ ..] => if let Value::Object(m) = into.entry(*k).or_insert_with(|| json!({})) { put(m, rest, v); },
    }
}
