//! Edits not saved yet (docs/design/photos.md, Editing): kept on this device
//! as they are made, sealed with its other small records and never in
//! storage, so an app that locks by itself or stops loses none of them.
use commonty_photos_core::library::Library;
use commonty_photos_core::recipe::Recipe;
use commonty_photos_store::library::Locals;
use commonty_photos_store::Photos;
use serde::{Deserialize, Serialize};

const NAME: &str = "drafts";
/// How many photos may have one: the oldest goes first.
const MOST: usize = 50;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    id: String,
    pub recipe: Recipe,
    /// What was saved when it was begun; none: no edits
    pub over: Option<Recipe>,
}

/// Every draft. What cannot be read now is an error: neither used nor written
/// over. A damaged file is kept beside (`Disk::kept`), as is one that opens
/// and is no list of drafts, and new ones begin.
fn all(on: &Locals) -> Result<Vec<Draft>, String> {
    // damage is said once, when it is set aside: read again it is none, or
    // still an error
    let Some(bytes) = on.get(NAME).or_else(|_| on.get(NAME))? else { return Ok(Vec::new()) };
    if let Ok(all) = serde_json::from_slice(&bytes) { return Ok(all); }
    on.put(&format!("{NAME}.unreadable-{}", blake3::hash(&bytes).to_hex()), &bytes)?;
    Ok(Vec::new())
}

pub fn of(lib: &Photos, id: &[u8; 32]) -> Result<Option<Draft>, String> {
    let _one = lib.local_turn();
    let id = hex::encode(id);
    Ok(all(&lib.locals())?.into_iter().find(|d| d.id == id))
}

/// The photo's draft from now on, or none. Those of photos deleted for good go.
pub fn keep(lib: &Photos, id: &[u8; 32], draft: Option<(Recipe, Option<Recipe>)>) -> Result<(), String> { keep_on(&lib.locals(), Some(lib.library()), id, draft) }

/// The same without the library, which a save on its way holds: a draft never
/// waits for one.
pub fn keep_on(on: &Locals, lib: Option<&Library>, id: &[u8; 32], draft: Option<(Recipe, Option<Recipe>)>) -> Result<(), String> {
    let _one = on.turn();
    let was = all(on)?;
    let name = hex::encode(id);
    let mut now: Vec<Draft> = was.iter().filter(|d| d.id != name && lib.is_none_or(|l| l.items.contains_key(&d.id))).cloned().collect();
    if let Some((recipe, over)) = draft {
        recipe.check()?;
        now.push(Draft { id: name, recipe, over });
    }
    now.drain(..now.len().saturating_sub(MOST));
    if now == was { return Ok(()); }
    on.put(NAME, &serde_json::to_vec(&now).map_err(|e| e.to_string())?)
}

/// `recipe` was saved: the draft of it goes. One of something else, made
/// while that save ran, stays.
pub fn saved(lib: &Photos, id: &[u8; 32], recipe: Option<&Recipe>) -> Result<(), String> {
    match of(lib, id)? {
        Some(d) if d.recipe == recipe.cloned().unwrap_or_default() => {
            let on = lib.locals();
            let _one = on.turn();
            let mut now = all(&on)?;
            now.retain(|x| *x != d);
            on.put(NAME, &serde_json::to_vec(&now).map_err(|e| e.to_string())?)
        }
        _ => Ok(()),
    }
}

/// After a change: a draft stays with a photo that is hidden or in Trash.
pub(crate) fn after(a: &crate::photos_after::After) -> Result<(), String> {
    if a.now == crate::photos_after::Now::Gone { tidy(&a.lib.read()) } else { Ok(()) }
}

/// Those of photos deleted for good go.
pub fn tidy(lib: &Photos) -> Result<(), String> { keep(lib, &[0; 32], None) }

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut all: Vec<_> = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).flat_map(|p| if p.is_dir() { files(&p) } else { vec![(p.clone(), std::fs::read(&p).unwrap())] }).collect();
        all.sort();
        all
    }
    fn away(f: &Path) -> PathBuf { PathBuf::from(format!("{}.away", f.display())) }
    fn turned(turns: u8) -> Recipe { Recipe { turns, ..Default::default() } }
    #[derive(Default)]
    struct Mem(Mutex<std::collections::BTreeMap<String, Vec<u8>>>);
    impl commonty_photos_store::Blobs for Mem {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(n).cloned().ok_or(format!("no {n}")) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.lock().unwrap().insert(n.into(), b.to_vec()); Ok(()) }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.lock().unwrap().remove(n); Ok(()) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { Ok(self.0.lock().unwrap().iter().filter(|(n, _)| n.starts_with(p)).map(|(n, b)| (n.clone(), b.len().to_string())).collect()) }
        fn age(&self) -> Option<i64> { Some(0) }
    }
    // two photos in a library, the first with a draft, and the draft's files
    fn world() -> (tempfile::TempDir, Photos, Vec<PathBuf>, [[u8; 32]; 2]) {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Photos::open(dir.path(), [1; 32], [2; 32]).unwrap();
        let ids = [40, 90].map(|side| {
            let up = commonty_photos_store::library::Upload { name: "a.jpg".into(), bytes: commonty_photos_render::sample(side, 40, 80), from: None, modified: 1_790_000_000, given: Default::default() };
            match &p.add(&Mem::default(), vec![up], 1_790_000_000).unwrap()[0] { commonty_photos_store::Added::Entry { id, .. } => *id, _ => panic!("not added") }
        });
        let before = files(dir.path());
        keep(&p, &ids[0], Some((turned(1), None))).unwrap();
        let new = files(dir.path()).into_iter().map(|f| f.0).filter(|f| !before.iter().any(|b| b.0 == *f)).collect();
        (dir, p, new, ids)
    }

    #[test]
    fn drafts_that_cannot_be_read_now_are_not_written_over() {
        let (_dir, p, at, [one, two]) = world();
        assert!(!at.is_empty());
        // reading each gives an error that is not damage
        for f in &at { std::fs::rename(f, away(f)).unwrap(); std::fs::create_dir(f).unwrap(); }
        assert!(of(&p, &one).is_err());
        assert!(keep(&p, &two, Some((turned(2), None))).is_err() && keep(&p, &one, None).is_err() && tidy(&p).is_err());
        for f in &at { std::fs::remove_dir(f).unwrap(); std::fs::rename(away(f), f).unwrap(); }
        keep(&p, &two, Some((turned(2), None))).unwrap();
        assert_eq!((of(&p, &one).unwrap().unwrap().recipe, of(&p, &two).unwrap().unwrap().recipe), (turned(1), turned(2)));
    }

    #[test]
    fn damaged_drafts_are_put_aside_and_new_ones_begin() {
        let (dir, p, at, [one, two]) = world();
        // one of its two copies damaged: nothing is lost
        std::fs::write(&at[0], b"broken").unwrap();
        assert_eq!(of(&p, &one).unwrap().unwrap().recipe, turned(1));
        for f in &at { std::fs::write(f, b"broken").unwrap(); }
        assert_eq!(of(&p, &one).unwrap(), None);
        keep(&p, &two, Some((turned(2), None))).unwrap();
        assert_eq!(of(&p, &two).unwrap().unwrap().recipe, turned(2));
        assert!(files(dir.path()).iter().any(|f| f.1 == b"broken"), "kept beside");
        // one that opens and is no list of drafts: a later version's, say
        p.put_local(NAME, b"{\"later\":1}").unwrap();
        assert_eq!(of(&p, &one).unwrap(), None);
        keep(&p, &two, Some((turned(3), None))).unwrap();
        let aside = format!("{NAME}.unreadable-{}", blake3::hash(b"{\"later\":1}").to_hex());
        assert_eq!(p.local(&aside).unwrap().unwrap(), b"{\"later\":1}");
        assert_eq!(of(&p, &two).unwrap().unwrap().recipe, turned(3));
    }
}
