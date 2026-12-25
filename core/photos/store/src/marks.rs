//! How solid a photo's marks are, and its last whole edit (photos.md,
//! Editing). One small record a photo, `photos/marks/<id>`, beside its entry:
//! versions that know no opacity rewrite entries, and never open this. A mark
//! is found by its own content, so marks they leave alone stay as they were.
use crate::Blobs;
use commonty_photos_core::library::Item;
use commonty_photos_core::recipe::{Mark, Recipe};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const FOLDER: &str = "photos/marks/";
pub(crate) fn name(id: &[u8; 32]) -> String { format!("{FOLDER}{}", hex::encode(id)) }

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Record {
    // a mark's content: the opacity of each mark that has it, in their order
    #[serde(default)]
    marks: BTreeMap<String, Vec<Option<f32>>>,
    // the whole edit as last saved by a version that knows this record, none
    // once reverted, and the entry's `changed` then
    #[serde(default)]
    made: Option<Recipe>,
    #[serde(default)]
    at: i64,
    // an edit another device saved that this one took the place of, until
    // the next save
    #[serde(default)]
    apart: Option<Recipe>,
    // what a later version keeps here
    #[serde(flatten)]
    other: Map<String, Value>,
}

/// A photo's edits as the editor and the export take them.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Edits {
    /// What is saved, each mark as solid as it was drawn
    pub edits: Option<Recipe>,
    /// What was saved here before another version saved over it
    pub made: Option<Recipe>,
    /// What another device saved that these took the place of
    pub apart: Option<Recipe>,
}

fn key(solid: &Mark) -> Result<String, String> {
    let bytes = serde_json::to_vec(solid).map_err(|e| e.to_string())?;
    Ok(hex::encode(&blake3::hash(&bytes).as_bytes()[..16]))
}

fn by_content(r: &Recipe) -> Result<BTreeMap<String, Vec<Option<f32>>>, String> {
    let mut out: BTreeMap<String, Vec<Option<f32>>> = BTreeMap::new();
    for (m, solid) in r.markup.iter().zip(&r.clone().solid().markup) { out.entry(key(solid)?).or_default().push(m.opacity()); }
    Ok(out)
}

/// An entry's edits with this record's part. No record: its marks are solid.
/// One that cannot be read now is an error, never a solid mark.
pub fn read(b: &dyn Blobs, i: &Item) -> Result<Edits, String> {
    // changed by nothing here: read so that what two devices saved apart is joined
    let Some(bytes) = b.update(&name(&i.id), join, &mut |_| Ok(None))? else { return Ok(Edits { edits: i.edits.clone(), ..Edits::default() }) };
    let r: Record = serde_json::from_slice(&bytes).map_err(|_| "how solid this photo's marks are does not read")?;
    if let Some(made) = &r.made {
        if i.edits.as_ref() == Some(&made.clone().solid()) { return Ok(Edits { edits: r.made, made: None, apart: r.apart }); }
    }
    let mut edits = i.edits.clone();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for m in edits.iter_mut().flat_map(|e| &mut e.markup) {
        let k = key(m)?;
        let n = seen.entry(k.clone()).or_default();
        m.set_opacity(r.marks.get(&k).and_then(|o| o.get(*n)).copied().flatten().filter(|o| (0.0..=1.0).contains(o)));
        *n += 1;
    }
    Ok(Edits { edits, made: r.made, apart: r.apart })
}

/// Written before the entry itself: if that then fails, the marks it still
/// has are found here as they were.
pub(crate) fn save(b: &dyn Blobs, id: &[u8; 32], edit: Option<&Recipe>, apart: Option<&Recipe>, at: i64) -> Result<(), String> {
    b.update(&name(id), join, &mut |now| {
        let mut r: Record = match now {
            Some(x) => serde_json::from_slice(x).map_err(|_| "how solid this photo's marks are does not read, so it is left as it is")?,
            None if edit.is_none() && apart.is_none() => return Ok(None),
            None => Record::default(),
        };
        // the marks of the edit before stay until the one after this
        let before = r.made.as_ref().map(by_content).transpose()?.unwrap_or_default();
        r.marks.retain(|k, _| before.contains_key(k));
        if let Some(e) = edit { r.marks.extend(by_content(e)?); }
        r.made = edit.cloned();
        r.apart = apart.cloned();
        r.at = at;
        serde_json::to_vec(&r).map(Some).map_err(|e| e.to_string())
    })?;
    Ok(())
}

/// Two devices' copies: every mark either has, and the later one's edit, as
/// the entry's is. The same whichever way round.
fn join(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let read = |x: &[u8]| serde_json::from_slice::<Record>(x).ok();
    let was = base.and_then(read).unwrap_or_default();
    let (a, b) = (read(a)?, read(b)?);
    let text = |r: &Record| serde_json::to_string(r).unwrap_or_default();
    let (first, second) = if (a.at, text(&a)) >= (b.at, text(&b)) { (a, b) } else { (b, a) };
    let keys: BTreeSet<&String> = first.marks.keys().chain(second.marks.keys()).collect();
    let marks = keys.into_iter().filter_map(|k| {
        let (x, y, old) = (first.marks.get(k), second.marks.get(k), was.marks.get(k));
        let v = if x.is_none() || (x == old && y.is_some()) { y } else { x };
        v.map(|v| (k.clone(), v.clone()))
    }).collect();
    // both saved: the one that is not shown is kept to be brought back
    let apart = if first.made != was.made && second.made != was.made && first.made != second.made && second.made.is_some() { second.made }
        else if first.apart == was.apart { second.apart } else { first.apart };
    let mut other = second.other;
    other.extend(first.other);
    serde_json::to_vec(&Record { marks, made: first.made, at: first.at, apart, other }).ok()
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
    fn record(r: &Recipe, at: i64) -> Record { Record { marks: by_content(r).unwrap(), made: Some(r.clone()), at, apart: None, other: Map::new() } }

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
        a.made = None; // reverted there
        a.other.insert("grid".into(), 4.into());
        let (a, b) = (serde_json::to_vec(&a).unwrap(), serde_json::to_vec(&record(&two, 3)).unwrap());
        let ab = join(Some(&base), &a, &b).unwrap();
        assert_eq!(ab, join(Some(&base), &b, &a).unwrap());
        let r: Record = serde_json::from_slice(&ab).unwrap();
        assert_eq!((r.marks.len(), r.at, r.made.as_ref(), r.other["grid"].as_i64()), (3, 3, Some(&two), Some(4)));
        assert_eq!(r.marks[&key(&one.clone().solid().markup[0]).unwrap()], [Some(0.6)], "the one changed since");
        assert!(join(None, &a, b"[]").is_none());
    }
}
