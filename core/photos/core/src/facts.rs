//! Small facts of a photo that came after the entry's first form (photos-import.md,
//! Facts): who is on it, archived, which photo it goes with, and its corrected
//! date and place (dates.rs). They are read
//! and written here alone, `Item::facts` and `Item::set_facts`, so that where
//! they are kept can change without anyone else knowing; each is a field of
//! its own there, so two devices that change different ones both win.
use crate::dates::{self, Dates};
use crate::fingerprint;
use crate::library::{Item, Library};
use serde::Deserialize;
use serde_json::{json, Value};

/// What a file is to the photo it goes with. One file is always one entry,
/// with its own original: a group is only this link, so nothing that frees
/// originals has to know of groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum As {
    /// a Live or motion photo's video: it shows and plays as part of its picture
    Motion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct With { pub of: [u8; 32], pub part: As }

/// What the person said of a photo's place among the shots of its moment
/// (similar.rs); nothing where the app is to see for itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stands {
    /// taken out: in no series
    pub apart: bool,
    /// put in the series this one is in
    pub beside: Option<[u8; 32]>,
    /// put on top of its series, and when: the last one is
    pub top: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// the names of those on it
    pub people: Vec<String>,
    /// kept, and out of the timeline
    pub archived: bool,
    pub with: Option<With>,
    /// what its source kept of it (its date among them) did not come with it
    pub bare: bool,
    pub import: Option<Import>,
    /// what was said of when and where it was taken, and what its file says
    pub dates: Dates,
    /// the photo this is an edited copy of: an entry of its own, that shows
    /// on top of that one. Kept as saved copies keep it (`copyOf`)
    pub copy_of: Option<[u8; 32]>,
}

/// The export it was brought in from, and whether anybody has changed it since:
/// nobody has while `at` is the number of its edits, as `Item::changed` has it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import { pub export: String, pub at: i64 }

/// The longest a video is that is taken for a photo's moving half
pub const MOST_MOTION_MS: u32 = 10_000;

fn with(i: &Item) -> Option<With> { read_with(i.other.get("with")?) }
/// The photo a stored `with` says it is a part of
pub fn part_of(w: &Value) -> Option<[u8; 32]> { read_with(w).map(|w| w.of) }
fn read_with(w: &Value) -> Option<With> {
    let of = fingerprint::parse(w["of"].as_str()?)?;
    match w["as"].as_str()? { "motion" => Some(With { of, part: As::Motion }), _ => None }
}

impl Item {
    /// Whether it can be a photo's moving half: a video no longer than any is
    pub fn may_move(&self) -> bool { self.media == 1 && (1..=MOST_MOTION_MS).contains(&self.duration_ms) }

    /// The names of those on it, nothing copied: a search asks it of every photo
    pub fn people(&self) -> impl Iterator<Item = &str> { self.other.get("people").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) }

    fn import(&self) -> Option<Import> {
        let i = self.other.get("import")?;
        Some(Import { export: i["export"].as_str()?.into(), at: i["at"].as_i64()? })
    }

    /// Whether it is as an import left it: no person has changed it since.
    pub fn untouched(&self) -> bool { self.import().is_some_and(|i| i.at == self.changed) }

    /// Said anew after a change that was no person's.
    pub fn still_untouched(&mut self) {
        if let Some(i) = self.import() { self.set_facts(&Facts { import: Some(Import { at: self.changed, ..i }), ..self.facts() }); }
    }

    /// A person changed it.
    pub fn touched(&mut self) {
        if let Some(i) = self.import() { self.set_facts(&Facts { import: Some(Import { at: -1, ..i }), ..self.facts() }); }
    }

    /// Of its facts the dates alone: a timeline asks it of every photo
    pub fn dates(&self) -> Dates { self.other.get("dates").and_then(|d| Dates::deserialize(d).ok()).unwrap_or_default() }

    /// Its date and place are shown by them from then on
    pub fn set_dates(&mut self, d: &Dates) {
        // what a later version wrote, and this one does not read, stays
        let read = |v: &Value| Dates::deserialize(v).is_ok();
        if d.is_empty() { if self.other.get("dates").is_some_and(read) { self.other.remove("dates"); } } else { self.other.insert("dates".into(), json!(d)); }
        dates::settle(self);
    }

    /// The one alone, nothing copied: every view asks it of every photo
    pub fn archived(&self) -> bool { self.other.get("archived") == Some(&Value::Bool(true)) }

    pub fn stands(&self) -> Stands {
        let Some(s) = self.other.get("series") else { return Stands::default() };
        Stands { apart: s["apart"] == true, beside: s["beside"].as_str().and_then(fingerprint::parse).filter(|i| *i != self.id), top: s["top"].as_i64() }
    }

    pub fn set_stands(&mut self, s: &Stands) {
        if *s == Stands::default() { self.other.remove("series"); return; }
        self.other.insert("series".into(), json!({ "apart": s.apart, "beside": s.beside.map(hex::encode), "top": s.top }));
    }

    pub fn facts(&self) -> Facts {
        Facts {
            people: self.people().map(str::to_string).collect(),
            archived: self.other.get("archived") == Some(&Value::Bool(true)),
            with: with(self),
            bare: self.other.get("bare") == Some(&Value::Bool(true)),
            import: self.import(),
            dates: self.dates(),
            copy_of: self.other.get("copyOf").and_then(Value::as_str).and_then(fingerprint::parse),
        }
    }

    pub fn set_facts(&mut self, f: &Facts) {
        let mut put = |k: &str, v: Option<Value>| match v { Some(v) => { self.other.insert(k.into(), v); } None => { self.other.remove(k); } };
        put("people", (!f.people.is_empty()).then(|| json!(f.people)));
        put("archived", f.archived.then_some(json!(true)));
        put("bare", f.bare.then_some(json!(true)));
        put("import", f.import.as_ref().map(|i| json!({ "export": i.export, "at": i.at })));
        put("copyOf", f.copy_of.map(|o| json!(hex::encode(o))));
        put("with", f.with.map(|w| json!({ "of": hex::encode(w.of), "as": match w.part { As::Motion => "motion" } })));
        self.set_dates(&f.dates);
    }
}

impl Library {
    /// Out of the timeline, or back in it. Hidden ones are not in it anyway:
    /// whether they are archived is as it was before they were hidden.
    pub fn archive(&mut self, id: &[u8; 32], on: bool) -> Result<(), String> {
        let f = Facts { archived: on, ..self.get(id).ok_or("no such photo")?.facts() };
        self.set_facts(id, &f)
    }

    pub fn set_facts(&mut self, id: &[u8; 32], f: &Facts) -> Result<(), String> {
        self.items.get_mut(id).ok_or("no such photo")?.set_facts(f);
        Ok(())
    }

    /// The photo this one is shown as part of: then it is nowhere on its own,
    /// and is hidden or in Trash as that photo is. None once that photo is gone.
    pub fn lead(&self, i: &Item) -> Option<&Item> { with(i).and_then(|w| self.get(&w.of)).filter(|l| l.id != i.id && with(l).is_none()) }

    /// What is shown as part of this photo.
    pub fn parts(&self, id: &[u8; 32]) -> Vec<[u8; 32]> {
        self.items.values().filter(|i| !i.other.is_empty() && with(i).is_some_and(|w| w.of == *id) && self.lead(i).is_some()).map(|i| i.id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{item, View};

    #[test]
    fn facts_are_kept_beside_what_a_later_version_wrote() {
        let mut i = item(1, 5);
        i.other.insert("later".into(), json!([1]));
        assert_eq!(i.facts(), Facts::default());
        let f = Facts { people: vec!["Ana".into()], archived: true, with: Some(With { of: [2; 32], part: As::Motion }), bare: true, import: Some(Import { export: "one".into(), at: 5 }), dates: Dates { file_only: true, ..Default::default() }, copy_of: Some([3; 32]) };
        i.set_facts(&f);
        // as the editor's saved copies have it
        assert_eq!(i.other["copyOf"], json!(hex::encode([3; 32])));
        let back: Item = serde_json::from_str(&serde_json::to_string(&i).unwrap()).unwrap();
        assert_eq!((back.facts(), &back.other["later"]), (f, &json!([1])));
        // what it does not know stays, with facts set and with none
        i.other.insert("dates".into(), json!({ "date": 5 }));
        i.set_facts(&i.facts());
        i.set_facts(&Facts::default());
        assert_eq!((&i.other["dates"], &i.other["later"], i.other.len()), (&json!({ "date": 5 }), &json!([1]), 2));
        // of a kind, or a shape, not known here: on its own
        for w in [json!({ "of": hex::encode([2; 32]), "as": "later" }), json!(7), json!({ "of": "x", "as": "motion" })] {
            i.other.insert("with".into(), w);
            assert_eq!(i.facts().with, None);
        }
    }

    #[test]
    fn archived_is_out_of_the_timeline_and_nowhere_else() {
        let mut l = Library::default();
        for n in 1..=3 { l.add(item(n, i64::from(n))).unwrap(); }
        let ids = |l: &Library, v| l.entries(v).iter().map(|e| e.id[0]).collect::<Vec<_>>();
        l.favourite(&[1; 32], true).unwrap();
        l.archive(&[1; 32], true).unwrap();
        assert_eq!((ids(&l, View::Timeline), ids(&l, View::Archive), ids(&l, View::Favourites)), (vec![2, 3], vec![1], vec![1]));
        assert!(l.entries(View::Archive)[0].flags & crate::index::ARCHIVED != 0);
        // hidden or in Trash, it is there alone; back from there it is archived still
        l.hide(&[1; 32], true).unwrap();
        assert_eq!((ids(&l, View::Archive), ids(&l, View::Hidden)), (vec![], vec![1]));
        l.hide(&[1; 32], false).unwrap();
        l.trash(&[1; 32], 9).unwrap();
        assert_eq!((ids(&l, View::Archive), ids(&l, View::Trash)), (vec![], vec![1]));
        l.restore(&[1; 32]).unwrap();
        assert_eq!(ids(&l, View::Archive), [1]);
        l.archive(&[1; 32], false).unwrap();
        assert_eq!((ids(&l, View::Timeline), ids(&l, View::Archive)), (vec![1, 2, 3], vec![]));
        assert!(l.get(&[1; 32]).unwrap().other.is_empty());
    }

    #[test]
    fn a_moving_half_shows_only_as_its_photo_until_that_is_gone() {
        let mut l = Library::default();
        for n in 1..=3 { l.add(item(n, i64::from(n))).unwrap(); }
        let of = |l: &mut Library, a: u8, b: u8| { let i = l.items.get_mut(&[a; 32]).unwrap(); i.set_facts(&Facts { with: Some(With { of: [b; 32], part: As::Motion }), ..i.facts() }); };
        let ids = |l: &Library, v| l.entries(v).iter().map(|e| e.id[0]).collect::<Vec<_>>();
        of(&mut l, 2, 1);
        assert_eq!((ids(&l, View::Timeline), l.parts(&[1; 32])), (vec![1, 3], vec![[2; 32]]));
        l.hide(&[1; 32], true).unwrap();
        assert_eq!((ids(&l, View::Timeline), ids(&l, View::Hidden)), (vec![3], vec![1]));
        l.drop_entry(&[1; 32]);
        assert_eq!(ids(&l, View::Timeline), [2, 3]);
        // two that name each other, one that names itself: none is lost from sight
        l.add(item(1, 1)).unwrap();
        of(&mut l, 1, 2);
        of(&mut l, 3, 3);
        assert_eq!(ids(&l, View::Timeline), [1, 2, 3]);
    }
}
