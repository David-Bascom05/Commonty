//! The person's own looks (photos.md, Filters: the spec): an edit's colours
//! saved under a name, or a preset brought in. One small record for the
//! account, `photos/looks`; what two devices change apart is joined, never
//! lost. An edit holds its look whole, so none here is ever needed to draw one.
use crate::Blobs;
use commonty_photos_core::looks::{self, Look, Tools};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const NAME: &str = "photos/looks";
/// How many are kept, and the longest one, as it is written.
pub const MOST: usize = 200;
const LONGEST: usize = 32 << 10;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Looks {
    // in the order they were saved
    #[serde(default)]
    pub saved: Vec<Saved>,
    // what a later version keeps here
    #[serde(flatten)]
    other: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    // stays when its name is changed
    pub id: String,
    pub name: String,
    pub tools: Tools,
    #[serde(flatten)]
    other: Map<String, Value>,
}
impl Saved {
    pub fn look(&self) -> Look { Look::new(&self.name, self.tools.clone()) }
}

/// One change; the stored record is read anew for each. `look` is an id or a name.
pub enum Change<'a> {
    Make { name: &'a str, tools: &'a Tools },
    Rename { look: &'a str, name: &'a str },
    Delete { look: &'a str },
}

impl Looks {
    /// The person's own by its id, or its name whatever its capitals.
    pub fn own(&self, look: &str) -> Result<&Saved, String> {
        if let Some(s) = self.saved.iter().find(|s| s.id == look) { return Ok(s); }
        let mut all = self.saved.iter().filter(|s| alike(&s.name, look));
        match (all.next(), all.next()) {
            (Some(s), None) => Ok(s),
            // each was named so on a device of its own
            (Some(_), Some(_)) => Err("more than one look has that name: say its id".into()),
            _ => Err("no such look".into()),
        }
    }
    /// The same, and those the app comes with.
    pub fn find(&self, look: &str) -> Result<Look, String> { looks::given(look).map_or_else(|| self.own(look).map(Saved::look), Ok) }

    /// Whether a look has that name, the app's or the person's own.
    pub fn taken(&self, name: &str) -> bool { looks::given(name).is_some() || self.saved.iter().any(|s| alike(&s.name, name)) }

    fn free<'n>(&self, name: &'n str, but: &str) -> Result<&'n str, String> {
        let name = looks::name(name)?;
        if looks::given(name).is_some() || self.saved.iter().any(|s| s.id != but && alike(&s.name, name)) { return Err("a look has that name already".into()); }
        Ok(name)
    }
}
fn alike(a: &str, b: &str) -> bool { a.trim().to_lowercase() == b.trim().to_lowercase() }

pub fn read(b: &dyn Blobs) -> Looks { b.get(NAME).ok().and_then(|x| serde_json::from_slice(&x).ok()).unwrap_or_default() }

pub fn change(b: &dyn Blobs, what: &Change) -> Result<Looks, String> {
    let id = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
    let wrote = b.update(NAME, join, &mut |now| {
        let mut l: Looks = match now {
            Some(x) => serde_json::from_slice(x).map_err(|_| "the saved looks do not read, so they are left as they are")?,
            None => Looks::default(),
        };
        match what {
            Change::Make { name, tools } => {
                let name = l.free(name, "")?.to_string();
                // what of an edit is a look's, and nothing else, whoever asks
                let tools = looks::made_of(tools);
                if tools.is_empty() { return Err("there is nothing to save: set its light or colours first".into()); }
                let look = Look::new(&name, tools);
                looks::check(&look.tool())?;
                if serde_json::to_vec(&look).map_err(|e| e.to_string())?.len() > LONGEST { return Err("that look is too large".into()); }
                if l.saved.len() >= MOST { return Err(format!("{MOST} looks are saved already; delete one first")); }
                l.saved.push(Saved { id: id.clone(), name, tools: look.tools, other: Map::new() });
            }
            Change::Rename { look, name } => {
                let id = l.own(look)?.id.clone();
                let name = l.free(name, &id)?.to_string();
                for s in l.saved.iter_mut().filter(|s| s.id == id) { s.name.clone_from(&name); }
            }
            Change::Delete { look } => {
                let id = l.own(look)?.id.clone();
                l.saved.retain(|s| s.id != id);
            }
        }
        serde_json::to_vec(&l).map(Some).map_err(|e| e.to_string())
    })?;
    Ok(wrote.and_then(|x| serde_json::from_slice(&x).ok()).unwrap_or_else(|| read(b)))
}

/// Two devices' copies: a look either saved is there, one either deleted is
/// not, a new name counts over the old one. The same whichever way round.
fn join(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let read = |x: &[u8]| serde_json::from_slice::<Looks>(x).ok();
    let (a, b) = (read(a)?, read(b)?);
    let was = base.and_then(read).unwrap_or_default();
    let text = |l: &Looks| serde_json::to_string(l).unwrap_or_default();
    let (first, second) = if text(&a) >= text(&b) { (a, b) } else { (b, a) };
    fn of<'a>(l: &'a Looks, id: &str) -> Option<&'a Saved> { l.saved.iter().find(|s| s.id == id) }
    let mut saved = Vec::new();
    for s in first.saved.iter().chain(second.saved.iter().filter(|s| of(&first, &s.id).is_none())) {
        match (of(&first, &s.id), of(&second, &s.id), of(&was, &s.id)) {
            (Some(x), Some(y), old) => saved.push(if old == Some(x) { y.clone() } else { x.clone() }),
            // on one side only: new there, or deleted by the other
            (_, _, old) => if old.is_none() { saved.push(s.clone()) },
        }
    }
    let mut other = second.other;
    other.extend(first.other);
    serde_json::to_vec(&Looks { saved, other }).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_photos_core::tools::Tool;
    use serde_json::json;

    #[derive(Default)]
    struct Mem(std::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>>);
    impl Blobs for Mem {
        fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(name).cloned().ok_or_else(|| "no such file".into()) }
        fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.lock().unwrap().insert(name.into(), bytes.to_vec()); Ok(()) }
        fn delete(&self, name: &str) -> Result<(), String> { self.0.lock().unwrap().remove(name); Ok(()) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { Ok(self.0.lock().unwrap().keys().filter(|k| k.starts_with(p)).map(|k| (k.clone(), String::new())).collect()) }
        fn age(&self) -> Option<i64> { Some(0) }
    }

    fn tools(v: Value) -> Tools { serde_json::from_value(v).unwrap() }
    fn sun() -> Tools { tools(json!({ "exposure": { "v": 1, "amount": 0.5 } })) }
    fn looks(all: &[(&str, &str)]) -> Vec<u8> {
        serde_json::to_vec(&Looks { saved: all.iter().map(|(id, n)| Saved { id: id.to_string(), name: n.to_string(), tools: sun(), other: Map::new() }).collect(), other: Map::new() }).unwrap()
    }

    #[test]
    fn a_look_is_made_renamed_found_and_deleted() {
        let b = Mem::default();
        let mut of = sun();
        // where pixels go, and what hides, are no part of it
        of.insert("perspective".into(), Tool::new(1, json!({ "vertical": 3, "horizontal": 0, "skew": 0, "lens": 1.44 })));
        let l = change(&b, &Change::Make { name: " Sun ", tools: &of }).unwrap();
        assert!(l.saved[0].name == "Sun" && l.saved[0].tools == sun());
        let id = l.saved[0].id.clone();
        for bad in ["sun", "FILM", " ", "a\nb"] { assert!(change(&b, &Change::Make { name: bad, tools: &of }).is_err(), "{bad}"); }
        assert!(change(&b, &Change::Make { name: "None", tools: &Tools::new() }).is_err());
        assert!(change(&b, &Change::Make { name: "Big", tools: &tools(json!({ "contrast": { "v": 9, "more": "a".repeat(LONGEST) } })) }).is_err());
        assert_eq!(change(&b, &Change::Rename { look: "sun", name: "SUN" }).unwrap().saved[0].name, "SUN");
        assert_eq!(read(&b).find(&id).unwrap().tools, sun());
        assert!(read(&b).find("film").unwrap().name == "Film" && read(&b).find("other").is_err());
        assert!(change(&b, &Change::Delete { look: "Film" }).is_err(), "those the app comes with stay");
        assert!(change(&b, &Change::Delete { look: &id }).unwrap().saved.is_empty());
    }

    #[test]
    fn what_two_devices_did_apart_is_joined_the_same_either_way_round() {
        let base = looks(&[("1", "Sun"), ("2", "Sea")]);
        let a = looks(&[("2", "Lake")]);
        let b = looks(&[("1", "Sun"), ("2", "Sea"), ("3", "Lake")]);
        let ab = join(Some(&base), &a, &b).unwrap();
        assert_eq!(ab, join(Some(&base), &b, &a).unwrap());
        let l: Looks = serde_json::from_slice(&ab).unwrap();
        let mut ids: Vec<&str> = l.saved.iter().map(|s| s.id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["2", "3"]);
        assert!(l.own("lake").unwrap_err().contains("more than one") && l.own("3").is_ok());
        assert!(join(None, &a, b"[]").is_none());
        // a later version's fields stay
        let later = br#"{"saved":[{"id":"9","name":"x","tools":{},"pinned":true}],"order":1}"#;
        let v: Value = serde_json::from_slice(&join(None, later, &a).unwrap()).unwrap();
        assert!(v["order"] == 1 && v.to_string().contains("pinned"), "{v}");
    }
}
