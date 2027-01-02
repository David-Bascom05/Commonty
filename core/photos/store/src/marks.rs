//! How solid a photo's marks are, and its last whole edit (photos.md,
//! Editing). One small record a photo, `photos/marks/<id>`, beside its entry:
//! versions that know no opacity rewrite entries, and never open this. A mark
//! is found by its own content, so marks they leave alone stay as they were.
//! Versions that know no tools leave them out of an entry they write for any
//! reason (a favourite, a caption): the whole edit here still has them.
use crate::Blobs;
use commonty_photos_core::library::Item;
use commonty_photos_core::recipe::{Mark, Recipe};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const FOLDER: &str = "photos/marks/";
pub(crate) fn name(id: &[u8; 32]) -> String { format!("{FOLDER}{}", hex::encode(id)) }

/// What the record says of one edit.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct State {
    // a mark's content: the opacity of each mark that has it, in their order
    #[serde(default)]
    marks: BTreeMap<String, Vec<Option<f32>>>,
    // the whole edit as last saved by a version that knows this record, none
    // once reverted, and the entry's `changed` then
    #[serde(default)]
    made: Option<Recipe>,
    #[serde(default)]
    at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Record {
    #[serde(flatten)]
    now: State,
    // of the edit the entry still holds, until the entry with `now` is written
    #[serde(default)]
    stored: Option<State>,
    // edits another device saved that another took the place of: each until a
    // save by someone who was shown it
    #[serde(default)]
    apart: Vec<Recipe>,
    // what a later version keeps here
    #[serde(flatten)]
    other: Map<String, Value>,
}

/// Whether an entry with `edits` holds the whole edit `made`: as it was
/// written, or by a version since that knows no tools.
fn held(made: &Recipe, edits: &Recipe) -> bool {
    let solid = made.clone().solid();
    *edits == solid || (edits.tools.is_empty() && !solid.tools.is_empty() && *edits == Recipe { tools: BTreeMap::new(), ..solid })
}

impl Record {
    /// What it says of this entry, and what it says of the other edit.
    fn of(self, i: &Item) -> (State, State) {
        let is = |s: &State| match (&s.made, &i.edits) { (Some(m), Some(e)) => held(m, e), (m, e) => m.is_none() && e.is_none() };
        match self.stored {
            None => (self.now, State::default()),
            Some(stored) => {
                let written = i.changed == self.now.at || (i.changed > self.now.at && (is(&self.now) || !is(&stored)));
                if written { (self.now, stored) } else { (stored, self.now) }
            }
        }
    }
}

/// A photo's edits as the editor and the export take them.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Edits {
    /// What is saved, each mark as solid as it was drawn
    pub edits: Option<Recipe>,
    /// What was saved here before another version saved over it
    pub made: Option<Recipe>,
    /// What another device saved that these took the place of
    pub apart: Vec<Recipe>,
}

impl Edits {
    /// Those of them that are not among `seen`.
    pub fn unseen(&self, seen: &[Recipe]) -> Vec<Recipe> {
        let mut out = Vec::new();
        for r in self.edits.iter().chain(&self.made).chain(&self.apart) { put_aside(&mut out, r, seen); }
        out
    }
}

/// `r` in `out` once, unless it is one of `but`.
fn put_aside(out: &mut Vec<Recipe>, r: &Recipe, but: &[Recipe]) {
    if !r.is_empty() && !but.contains(r) && !out.contains(r) { out.push(r.clone()); }
}

fn key(solid: &Mark) -> Result<String, String> {
    let bytes = serde_json::to_vec(solid).map_err(|e| e.to_string())?;
    Ok(hex::encode(&blake3::hash(&bytes).as_bytes()[..16]))
}

fn by_content(r: &Recipe) -> Result<BTreeMap<String, Vec<Option<f32>>>, String> {
    let mut out: BTreeMap<String, Vec<Option<f32>>> = BTreeMap::new();
    // by what the entry has of each: none, or several where the edge cuts it
    for m in &r.markup { for solid in m.kept() { out.entry(key(&solid)?).or_default().push(m.opacity()); } }
    Ok(out)
}

/// An entry's edits with this record's part. No record: its marks are solid.
/// One that cannot be read now is an error, never a solid mark.
pub fn read(b: &dyn Blobs, i: &Item) -> Result<Edits, String> {
    // changed by nothing here: read so that what two devices saved apart is joined
    of(b.update(&name(&i.id), join, &mut |_| Ok(None))?, i)
}

/// The same from this device alone: a record that is not on it is none
pub(crate) fn read_here(b: &dyn Blobs, i: &Item) -> Result<Edits, String> { of(b.update_here(&name(&i.id), join, &mut |_| Ok(None))?, i) }

fn of(record: Option<Vec<u8>>, i: &Item) -> Result<Edits, String> {
    let Some(bytes) = record else { return Ok(Edits { edits: i.edits.clone(), ..Edits::default() }) };
    let r: Record = serde_json::from_slice(&bytes).map_err(|_| "how solid this photo's marks are does not read")?;
    let kept = r.apart.clone();
    let apart = |shown: [&Option<Recipe>; 2]| kept.iter().filter(|r| !shown.contains(&&Some((*r).clone()))).cloned().collect();
    let (r, spare) = r.of(i);
    if let Some(made) = &r.made {
        if i.edits.as_ref().is_some_and(|e| held(made, e)) { let apart = apart([&r.made, &None]); return Ok(Edits { edits: r.made, made: None, apart }); }
    }
    let mut edits = i.edits.clone();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for m in edits.iter_mut().flat_map(|e| &mut e.markup) {
        let k = key(m)?;
        let n = seen.entry(k.clone()).or_default();
        let known = r.marks.get(&k).or_else(|| spare.marks.get(&k));
        m.set_opacity(known.and_then(|o| o.get(*n)).copied().flatten().filter(|o| (0.0..=1.0).contains(o)));
        *n += 1;
    }
    let apart = apart([&edits, &r.made]);
    Ok(Edits { edits, made: r.made, apart })
}

/// When the latest edit was made that the record on this device knows of
pub(crate) fn latest(b: &dyn Blobs, id: &[u8; 32]) -> Result<i64, String> {
    let Some(bytes) = b.update_here(&name(id), join, &mut |_| Ok(None))? else { return Ok(i64::MIN) };
    let r: Record = serde_json::from_slice(&bytes).map_err(|_| "how solid this photo's marks are does not read, so it is left as it is")?;
    Ok(r.now.at.max(r.stored.map_or(i64::MIN, |s| s.at)))
}

fn change(b: &dyn Blobs, id: &[u8; 32], to: impl Fn(Option<Record>) -> Result<Option<Record>, String>) -> Result<(), String> {
    b.update_here(&name(id), join, &mut |now| {
        let r = now.map(|x| serde_json::from_slice(x).map_err(|_| "how solid this photo's marks are does not read, so it is left as it is")).transpose()?;
        to(r)?.map(|r| serde_json::to_vec(&r).map_err(|e| e.to_string())).transpose()
    })?;
    Ok(())
}

/// Written before the entry `i` is with this edit. What the record says of
/// the edit still stored stays whole beside it, however often the entry's
/// writing fails, until `settle`. `instead`: what is put aside for it; what
/// it takes the place of and is not among `seen` is put aside too.
pub(crate) fn save(b: &dyn Blobs, i: &Item, edit: Option<&Recipe>, seen: &[Recipe], instead: &[Recipe], at: i64) -> Result<(), String> {
    change(b, &i.id, |r| {
        if r.is_none() && edit.is_none() && instead.is_empty() { return Ok(None); }
        let r = r.unwrap_or_default();
        let (other, mut apart) = (r.other.clone(), r.apart.clone());
        let (stored, _) = r.of(i);
        for r in instead { put_aside(&mut apart, r, &[]); }
        if let Some(r) = &stored.made { put_aside(&mut apart, r, seen); }
        // the marks of the edit before stay until the one after this
        let mut marks = stored.made.as_ref().map(by_content).transpose()?.unwrap_or_default();
        for (k, v) in &mut marks { if let Some(was) = stored.marks.get(k) { v.clone_from(was); } }
        if let Some(e) = edit { marks.extend(by_content(e)?); }
        Ok(Some(Record { now: State { marks, made: edit.cloned(), at }, stored: Some(stored), apart, other }))
    })
}

/// The entry with the edit of `at` is written: what is put aside is what the
/// person has not seen, and what they chose this one over.
pub(crate) fn settle(b: &dyn Blobs, id: &[u8; 32], seen: &[Recipe], instead: &[Recipe], at: i64) -> Result<(), String> {
    change(b, id, |r| Ok(r.filter(|r| r.now.at == at).map(|mut r| {
        r.apart.retain(|x| r.now.made.as_ref() != Some(x) && (instead.contains(x) || !seen.contains(x)));
        Record { stored: None, ..r }
    })))
}

/// The entry with the edit of `at` was not written: the record is what it was.
pub(crate) fn take_back(b: &dyn Blobs, id: &[u8; 32], at: i64) -> Result<(), String> {
    change(b, id, |r| Ok(r.filter(|r| r.now.at == at).and_then(|r| Some(Record { now: r.stored?, stored: None, ..r }))))
}

/// Two devices' copies: every mark either has, and the later one's edit, as
/// the entry's is. The same whichever way round.
pub(crate) fn join(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let read = |x: &[u8]| serde_json::from_slice::<Record>(x).ok();
    let was = base.and_then(read).unwrap_or_default();
    let (a, b) = (read(a)?, read(b)?);
    let text = |r: &Record| serde_json::to_string(r).unwrap_or_default();
    let (first, second) = if (a.now.at, text(&a)) >= (b.now.at, text(&b)) { (a, b) } else { (b, a) };
    let keys: BTreeSet<&String> = first.now.marks.keys().chain(second.now.marks.keys()).collect();
    let marks = keys.into_iter().filter_map(|k| {
        let (x, y, old) = (first.now.marks.get(k), second.now.marks.get(k), was.now.marks.get(k));
        let v = if x.is_none() || (x == old && y.is_some()) { y } else { x };
        v.map(|v| (k.clone(), v.clone()))
    }).collect();
    // what is put aside on either and was taken away on neither; and when both
    // saved, the one that is not shown
    let (one, two, old) = (&first.apart, &second.apart, &was.apart);
    let mut apart = Vec::new();
    for r in one.iter().chain(two).filter(|r| !old.contains(r) || (one.contains(r) && two.contains(r))) { put_aside(&mut apart, r, &[]); }
    if first.now.at != was.now.at && second.now.at != was.now.at {
        if let Some(r) = &second.now.made { put_aside(&mut apart, r, first.now.made.as_slice()); }
    }
    // the later one's entry not written yet: what is stored is the later of
    // the one it was made over and the other device's
    let stored = first.stored.map(|s| {
        let there = second.stored.unwrap_or(second.now);
        if there.at > s.at { there } else { s }
    });
    let mut other = second.other;
    other.extend(first.other);
    serde_json::to_vec(&Record { now: State { marks, ..first.now }, stored, apart, other }).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(x: f32, o: Option<f32>) -> Value {
        let mut m = serde_json::json!({ "kind": "rect", "rect": { "x": x, "y": 0.1, "w": 0.3, "h": 0.7 }, "color": "#ff0000", "width": 0.01 });
        if let Some(o) = o { m["opacity"] = o.into(); }
        m
    }
    fn recipe(marks: &[Value]) -> Recipe { serde_json::from_value(serde_json::json!({ "markup": marks })).unwrap() }
    fn record(r: &Recipe, at: i64) -> Record { Record { now: State { marks: by_content(r).unwrap(), made: Some(r.clone()), at }, ..Record::default() } }

    // a stored record is found again by every later build
    #[test]
    fn a_marks_key_is_what_it_was() {
        assert_eq!(key(&recipe(&[mark(0.1, None)]).markup[0]).unwrap(), "90c0ca123aec985815df03cb08572829");
        // as another version writes its numbers
        let theirs: Mark = serde_json::from_str(r##"{"color":"#ff0000","kind":"rect","rect":{"h":0.699999988079071,"w":0.30000001192092896,"x":0.10000000149011612,"y":0.10000000149011612},"width":0.009999999776482582}"##).unwrap();
        assert_eq!(key(&theirs).unwrap(), "90c0ca123aec985815df03cb08572829");
    }

    #[test]
    fn two_devices_marks_are_all_kept_the_same_either_way_round() {
        let (one, two) = (recipe(&[mark(0.1, Some(0.3)), mark(0.2, None)]), recipe(&[mark(0.1, Some(0.6)), mark(0.4, Some(0.5))]));
        let base = serde_json::to_vec(&record(&one, 1)).unwrap();
        let mut a = record(&one, 2);
        a.now.made = None; // reverted there
        a.other.insert("grid".into(), 4.into());
        let (a, b) = (serde_json::to_vec(&a).unwrap(), serde_json::to_vec(&record(&two, 3)).unwrap());
        let ab = join(Some(&base), &a, &b).unwrap();
        assert_eq!(ab, join(Some(&base), &b, &a).unwrap());
        let r: Record = serde_json::from_slice(&ab).unwrap();
        assert_eq!((r.now.marks.len(), r.now.at, r.now.made.as_ref(), r.other["grid"].as_i64()), (3, 3, Some(&two), Some(4)));
        assert_eq!(r.now.marks[&key(&one.clone().solid().markup[0]).unwrap()], [Some(0.6)], "the one changed since");
        assert!(join(None, &a, b"[]").is_none());
    }

    // a device whose entry is not written yet, and another that saved
    #[test]
    fn the_stored_edits_state_outlives_a_join() {
        let r = |x: f32| recipe(&[mark(x, Some(x))]);
        let mut a = record(&r(0.3), 9);
        a.stored = Some(record(&r(0.1), 1).now);
        for (b, stored) in [(record(&r(0.2), 5), 5), (record(&r(0.1), 1), 1)] {
            let (x, y) = (serde_json::to_vec(&a).unwrap(), serde_json::to_vec(&b).unwrap());
            let ab = join(None, &x, &y).unwrap();
            assert_eq!(ab, join(None, &y, &x).unwrap());
            let j: Record = serde_json::from_slice(&ab).unwrap();
            assert_eq!((j.now.at, j.stored.unwrap().at), (9, stored));
        }
    }
}
