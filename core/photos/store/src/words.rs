//! The text read in photos (photos.md, Text in photos): kept in the account's own storage, sealed as the photos are, so
//! that a photo is read once and found on every device. One record a month, `photos/words/<month>`: photos are read the
//! newest first, and a month's are then written together. This is the one place where it is read and written.
//!
//! Hidden and Trash have none here: `Words::wanting` never names one, `Words::leaving` takes away what one has, and nothing
//! is given out without the library beside it.
use crate::Blobs;
use commonty_ai_reading::{Line, Text};
use commonty_photos_core::library::{entry, Item, Library};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const FOLDER: &str = "photos/words/";
type Id = [u8; 32];

/// A line in few bytes: the text, its corners in ten thousandths of the picture, where each character ends in
/// thousandths of the line, and how sure the model was in hundredths
type Short = (String, [i32; 8], Vec<u16>, u8);

/// What was read in one photo; no lines where there was no text
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    /// the model that read it
    by: String,
    /// the picture it was read in: another edit of the photo is another picture
    of: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    lines: Vec<Short>,
}

type Month = BTreeMap<String, Kept>;

fn short(l: &Line) -> Short {
    let at = |v: f32, all: f32| (v.clamp(0.0, 1.0) * all).round();
    let mut corners = [0; 8];
    corners.iter_mut().zip(l.corners.iter().flatten()).for_each(|(c, v)| *c = at(*v, 1e4) as i32);
    (l.text.clone(), corners, l.ends.iter().map(|e| at(*e, 1e3) as u16).collect(), at(l.sure, 100.0) as u8)
}

fn whole((text, c, ends, sure): &Short) -> Line {
    let p = |i: usize| [c[i] as f32 / 1e4, c[i + 1] as f32 / 1e4];
    Line { text: text.clone(), corners: [p(0), p(2), p(4), p(6)], ends: ends.iter().map(|e| f32::from(*e) / 1e3).collect(), sure: f32::from(*sure) / 100.0 }
}

/// Which picture of a photo is shown: as it was taken, or with these edits
fn shown(i: &Item) -> String { if i.edits.is_some() { format!("{}/{}", i.content, i.changed) } else { i.content.clone() } }

/// Whether its text may be known: never of one in Hidden or Trash, and none of a video yet
fn readable(i: &Item) -> bool { !i.hidden && i.trashed.is_none() && i.media != 1 }

fn of(b: &[u8]) -> Result<Month, String> { serde_json::from_slice(b).map_err(|_| "the text read in photos does not read, so it is left as it is".into()) }

/// Two devices' copies. What one took away the other's copy does not bring back; read on both, one of the two is kept, the
/// same whichever way round
fn join(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let (mut a, mut b) = (of(a).ok()?, of(b).ok()?);
    let was = base.and_then(|x| of(x).ok()).unwrap_or_default();
    let ids: BTreeSet<String> = a.keys().chain(b.keys()).cloned().collect();
    let mut out = Month::new();
    for id in ids {
        let (old, mine, theirs) = (was.get(&id), a.remove(&id), b.remove(&id));
        let kept = match (mine, theirs) {
            (Some(m), Some(t)) if old == Some(&m) => Some(t),
            (Some(m), Some(t)) if old == Some(&t) => Some(m),
            (Some(m), Some(t)) => Some(if (&m.by, &m.of, &m.lines) >= (&t.by, &t.of, &t.lines) { m } else { t }),
            (one, other) => one.or(other).filter(|_| old.is_none()),
        };
        if let Some(k) = kept { out.insert(id, k); }
    }
    serde_json::to_vec(&out).ok()
}

struct One { kept: Kept, month: String, low: Vec<String> }

/// All of it, as this device holds it while it is unlocked
#[derive(Default)]
pub struct Words { all: HashMap<Id, One> }

/// A line a search found
#[derive(Clone, Debug, PartialEq)]
pub struct Found<'a> { pub id: Id, pub line: usize, pub text: &'a str }

impl Words {
    pub fn open(b: &dyn Blobs) -> Result<Words, String> {
        let mut w = Words::default();
        for (name, _) in b.list(FOLDER)? {
            // what two devices wrote apart is joined with its month as that is read
            if !name[FOLDER.len()..].bytes().all(|c| c.is_ascii_digit()) { continue; }
            let Some(bytes) = b.update(&name, join, &mut |_| Ok(None))? else { continue };
            match of(&bytes) { Ok(m) => w.month(&name, m), Err(e) => eprintln!("photos: {e}") }
        }
        Ok(w)
    }

    fn month(&mut self, name: &str, month: Month) {
        self.all.retain(|_, o| o.month != name);
        for (id, kept) in month {
            let Some(id) = commonty_photos_core::fingerprint::parse(&id) else { continue };
            let low = kept.lines.iter().map(|l| l.0.to_lowercase()).collect();
            self.all.insert(id, One { kept, month: name.to_string(), low });
        }
    }

    /// The photos still to be read by the model `by`, the newest first
    pub fn wanting(&self, lib: &Library, by: &str) -> Vec<Id> {
        let mut out: Vec<&Item> = lib.items.values().filter(|i| readable(i) && !self.has(i, by)).collect();
        out.sort_by(|a, b| b.taken.cmp(&a.taken).then(a.id.cmp(&b.id)));
        out.into_iter().map(|i| i.id).collect()
    }

    /// Whether this model has read the photo as it is shown now
    pub fn has(&self, i: &Item, by: &str) -> bool { self.all.get(&i.id).is_some_and(|o| o.kept.by == by && o.kept.of == shown(i)) }

    /// Whether anything read in that photo is held, however it stands now
    pub fn holds(&self, id: &Id) -> bool { self.all.contains_key(id) }

    /// What was read in it, as it is shown now. None: not read yet, or not to be
    pub fn text(&self, i: &Item) -> Option<Text> {
        let o = self.all.get(&i.id).filter(|o| readable(i) && o.kept.of == shown(i))?;
        Some(Text { lines: o.kept.lines.iter().map(whole).collect() })
    }

    /// Whether a line of it has this word, which is in small letters: at the beginning of one of its words, or, for a longer
    /// word and for languages without spaces between words, anywhere in one
    pub fn say(&self, i: &Item, word: &str) -> bool { self.lines_with(i, word).next().is_some() }

    /// The first line with one of these words
    pub fn line(&self, i: &Item, words: &[String]) -> Option<Found<'_>> {
        let line = words.iter().find_map(|w| self.lines_with(i, w).next())?;
        Some(Found { id: i.id, line, text: &self.all.get(&i.id)?.kept.lines[line].0 })
    }

    /// The lines with this word, by their place in `text`
    pub fn lines<'a>(&'a self, i: &Item, word: &'a str) -> impl Iterator<Item = usize> + 'a { self.lines_with(i, word) }

    fn lines_with<'a>(&'a self, i: &Item, word: &'a str) -> impl Iterator<Item = usize> + 'a {
        let one = self.all.get(&i.id).filter(|o| !word.is_empty() && readable(i) && o.kept.of == shown(i));
        one.into_iter().flat_map(|o| o.low.iter().enumerate()).filter(|(_, l)| says(l, word)).map(|(n, _)| n)
    }

    /// What is to be stored of what was read in some photos, each as it was then: one hidden, deleted or edited meanwhile is
    /// left out
    pub fn adding(&self, lib: &Library, by: &str, read: &[(Item, Text)]) -> Plan {
        let mut plan = Plan::default();
        for (was, text) in read {
            let Some(now) = lib.get(&was.id).filter(|now| readable(now) && shown(now) == shown(was)) else { continue };
            let kept = Kept { by: by.into(), of: shown(now), lines: text.lines.iter().map(short).collect() };
            // one whose date was corrected stays where it was first put
            let month = self.all.get(&now.id).map_or_else(|| format!("{FOLDER}{}", entry(now).month()), |o| o.month.clone());
            plan.0.entry(month).or_default().insert(hex::encode(now.id), Some(kept));
        }
        plan
    }

    /// The text to take away: of every photo that is hidden, in Trash or gone
    pub fn leaving(&self, lib: &Library) -> Plan {
        let mut plan = Plan::default();
        for (id, o) in &self.all {
            if !lib.get(id).is_some_and(readable) { plan.0.entry(o.month.clone()).or_default().insert(hex::encode(id), None); }
        }
        plan
    }

    /// Their text is out of memory at once; that there was some stays known, for `leaving`
    pub fn let_go(&mut self, lib: &Library) -> bool {
        let mut some = false;
        for (_, o) in self.all.iter_mut().filter(|(id, _)| !lib.get(id).is_some_and(readable)) {
            some = true;
            o.kept = Kept::default();
            o.low = Vec::new();
        }
        some
    }

    /// Whether any text of it is in memory
    pub fn holds(&self, id: &Id) -> bool { self.all.get(id).is_some_and(|o| !o.kept.lines.is_empty()) }

    /// What was stored, as it now is there
    pub fn take(&mut self, saved: Saved) { for (name, month) in saved.0 { self.month(&name, month); } }

    /// All of it, for good: reading was switched off
    pub fn forget(&mut self, b: &dyn Blobs) -> Result<(), String> {
        self.all.clear();
        for (name, _) in b.list(FOLDER)? { b.delete(&name)?; }
        Ok(())
    }
}

/// Changes to what is stored, by month: made while the library is held, and saved when neither it nor `Words` is
#[derive(Default)]
pub struct Plan(BTreeMap<String, BTreeMap<String, Option<Kept>>>);
/// The months a plan changed, for `Words::take`
#[must_use]
pub struct Saved(Vec<(String, Month)>);

impl Plan {
    pub fn is_empty(&self) -> bool { self.0.is_empty() }

    pub fn save(self, b: &dyn Blobs) -> Result<Saved, String> {
        let mut out = Vec::new();
        for (name, changes) in self.0 {
            let now = b.update(&name, join, &mut |was| {
                let mut m = was.map_or(Ok(Month::new()), of)?;
                let before = m.clone();
                for (id, kept) in &changes {
                    match kept { Some(k) => { m.insert(id.clone(), k.clone()); } None => { m.remove(id); } }
                }
                if m == before { return Ok(None); }
                serde_json::to_vec(&m).map(Some).map_err(|e| e.to_string())
            })?;
            let month = now.as_deref().map_or(Ok(Month::new()), of)?;
            if month.is_empty() && now.is_some() { b.delete(&name)?; }
            out.push((name, month));
        }
        Ok(Saved(out))
    }
}

/// A letter of a language that writes without spaces between its words
fn unspaced(c: char) -> bool { matches!(c as u32, 0x0E00..=0x0EFF | 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF) }

fn says(line: &str, word: &str) -> bool {
    // a reader joins words that stand close: "storage41.2"
    if word.chars().count() > 4 || word.chars().any(|c| unspaced(c) || !c.is_alphanumeric()) { return line.contains(word); }
    line.split(|c: char| !c.is_alphanumeric()).any(|p| p.starts_with(word) || (p.chars().any(unspaced) && p.contains(word)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);
    impl Blobs for Mem {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(n).cloned().ok_or("not there".into()) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.lock().unwrap().insert(n.into(), b.to_vec()); Ok(()) }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.lock().unwrap().remove(n); Ok(()) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { Ok(self.0.lock().unwrap().iter().filter(|(n, _)| n.starts_with(p)).map(|(n, b)| (n.clone(), b.len().to_string())).collect()) }
        fn age(&self) -> Option<i64> { Some(0) }
    }

    fn put(w: &mut Words, b: &Mem, lib: &Library, by: &str, read: Vec<(Item, Text)>) { let s = w.adding(lib, by, &read).save(b).unwrap(); w.take(s); }

    const DAY: i64 = 86_400;

    fn photo(n: u8, taken: i64) -> Item {
        serde_json::from_value(serde_json::json!({ "id": hex::encode([n; 32]), "fp": hex::encode([n; 32]), "content": hex::encode([n; 32]),
            "taken": taken, "bytes": 10, "width": 4, "height": 3, "media": 0, "name": "a.jpg", "kind": "image/jpeg" })).unwrap()
    }
    fn library(n: u8) -> Library {
        let mut l = Library::default();
        (1..=n).for_each(|n| l.add(photo(n, i64::from(n) * 20 * DAY)).unwrap());
        l
    }
    fn text(lines: &[&str]) -> Text {
        let line = |t: &&str| Line { text: t.to_string(), corners: [[0.1, 0.2], [0.5, 0.2], [0.5, 0.25], [0.1, 0.25]], ends: (1..=t.chars().count()).map(|i| i as f32 / 100.0).collect(), sure: 0.97 };
        Text { lines: lines.iter().map(line).collect() }
    }
    fn read(lib: &Library, n: u8, lines: &[&str]) -> (Item, Text) { (lib.get(&[n; 32]).unwrap().clone(), text(lines)) }

    #[test]
    fn what_was_read_is_there_on_another_device_and_is_not_read_twice() {
        let (b, lib) = (Mem::default(), library(4));
        let mut w = Words::open(&b).unwrap();
        assert_eq!(w.wanting(&lib, "m1"), [[4; 32], [3; 32], [2; 32], [1; 32]], "the newest first");
        put(&mut w, &b, &lib, "m1", vec![read(&lib, 4, &["Your code is 482913"]), read(&lib, 2, &[])]);
        for w in [&w, &Words::open(&b).unwrap()] {
            assert_eq!(w.wanting(&lib, "m1"), [[3; 32], [1; 32]], "one without text is not read again either");
            assert_eq!(w.text(lib.get(&[4; 32]).unwrap()), Some(text(&["Your code is 482913"])));
            assert_eq!(w.text(lib.get(&[2; 32]).unwrap()), Some(Text::default()));
            assert_eq!(w.text(lib.get(&[1; 32]).unwrap()), None);
            // another model reads all of them, and what there is stays until it has
            assert_eq!(w.wanting(&lib, "m2").len(), 4);
        }
    }

    #[test]
    fn a_hidden_or_deleted_photos_text_is_neither_read_nor_given_nor_kept() {
        let (b, mut lib) = (Mem::default(), library(4));
        let mut w = Words::default();
        put(&mut w, &b, &lib, "m", (1..=3).map(|n| read(&lib, n, &["secret plan"])).collect());
        let late = read(&lib, 4, &["secret plan"]);
        lib.hide(&[1; 32], true).unwrap();
        lib.trash(&[2; 32], 5).unwrap();
        lib.drop_entry(&[3; 32]);
        lib.hide(&[4; 32], true).unwrap();
        // at once, before anything is taken away
        for n in [1, 2] {
            let i = lib.get(&[n; 32]).unwrap();
            assert!(w.text(i).is_none() && !w.say(i, "secret") && w.line(i, &["secret".into()]).is_none());
        }
        assert!(w.wanting(&lib, "m2").is_empty());
        // nor held in memory, while what is stored is still known to be there
        assert!(w.let_go(&lib) && !w.holds(&[1; 32]) && !w.leaving(&lib).is_empty());
        // hidden while it was being read
        put(&mut w, &b, &lib, "m", vec![late]);
        let gone = w.leaving(&lib).save(&b).unwrap();
        w.take(gone);
        assert!(w.leaving(&lib).is_empty());
        assert!(b.0.lock().unwrap().is_empty(), "nothing of it is left in storage");
        // shown again, it is read again
        lib.hide(&[1; 32], false).unwrap();
        assert!(w.text(lib.get(&[1; 32]).unwrap()).is_none() && w.wanting(&lib, "m") == [[1; 32]]);
    }

    #[test]
    fn an_edit_is_another_picture() {
        let (b, mut lib) = (Mem::default(), library(1));
        let mut w = Words::default();
        put(&mut w, &b, &lib, "m", vec![read(&lib, 1, &["4111 1111"])]);
        let was = lib.get(&[1; 32]).unwrap().clone();
        lib.items.values_mut().for_each(|i| (i.changed, i.edits) = (9, Some(Default::default())));
        let i = lib.get(&[1; 32]).unwrap();
        // what the edit covered is not found any more
        assert!(w.text(i).is_none() && !w.say(i, "4111") && w.wanting(&lib, "m").len() == 1);
        // nor is what was read before the edit taken for it
        put(&mut w, &b, &lib, "m", vec![(was, text(&["4111 1111"]))]);
        assert!(w.text(i).is_none());
    }

    #[test]
    fn two_devices_copies_are_joined_and_what_one_took_away_stays_away() {
        let k = |by: &str| Kept { by: by.into(), of: "c".into(), lines: vec![] };
        let m = |v: &[(&str, &str)]| serde_json::to_vec(&v.iter().map(|(i, by)| (i.to_string(), k(by))).collect::<Month>()).unwrap();
        let base = m(&[("a", "1"), ("b", "1"), ("c", "1")]);
        let (x, y) = (m(&[("b", "1"), ("c", "2"), ("d", "1")]), m(&[("a", "1"), ("b", "1"), ("c", "1"), ("e", "1"), ("d", "2")]));
        let want = m(&[("b", "1"), ("c", "2"), ("d", "2"), ("e", "1")]);
        assert_eq!(join(Some(&base), &x, &y).unwrap(), want);
        assert_eq!(join(Some(&base), &y, &x).unwrap(), want, "the same whichever way round");
        assert_eq!(join(None, b"no", &y), None);
    }

    #[test]
    fn words_are_found_as_a_person_types_them() {
        let (b, lib) = (Mem::default(), library(1));
        let mut w = Words::default();
        put(&mut w, &b, &lib, "m", vec![read(&lib, 1, &["CAUTION-ALLIGATORS", "Storage41.2 GB", "河滨公园禁止骑车", "Location of the café"])]);
        let i = lib.get(&[1; 32]).unwrap();
        for q in ["caution", "alli", "gators", "41.2", "公园", "禁止", "café", "gb", "of"] { assert!(w.say(i, q), "{q}"); }
        for q in ["", "cat", "gat", "公车", "482913"] { assert!(!w.say(i, q), "{q}"); }
        assert_eq!(w.line(i, &["nothing".into(), "公园".into()]), Some(Found { id: [1; 32], line: 2, text: "河滨公园禁止骑车" }));
    }

    #[test]
    fn a_damaged_month_holds_up_no_other_and_switching_off_takes_all_away() {
        let (b, lib) = (Mem::default(), library(4));
        let mut w = Words::default();
        put(&mut w, &b, &lib, "m", (1..=4).map(|n| read(&lib, n, &["text"])).collect());
        let months = b.list(FOLDER).unwrap();
        assert!(months.len() > 1);
        b.put(&months[0].0, b"{").unwrap();
        let mut w = Words::open(&b).unwrap();
        assert!(!w.wanting(&lib, "m").is_empty() && w.wanting(&lib, "m").len() < 4);
        w.forget(&b).unwrap();
        assert!(b.0.lock().unwrap().is_empty() && w.wanting(&lib, "m").len() == 4);
    }
}
