//! When photos leave Trash for good: a collage that has one keeps its picture
//! of it. What of a collage cannot be read is needed, and nothing leaves; a
//! Hidden photo leaves no picture in a collage that is not; the picture is
//! drawn with the photo's edit, never the bare one.
use super::*;
use commonty_photos_collage::Tile;

/// Before photos leave for good: each collage that has one keeps its picture,
/// drawn as it shows it. Which may go then: what cannot be read is needed.
pub(crate) fn before(b: &dyn Blobs, Leaving { leaving, shown }: &Leaving) -> Result<Checked, String> {
    let mut stay = BTreeSet::new();
    // the entries of those a collage has, as their pictures were kept of them
    let mut of: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    if leaving.is_empty() { return Ok(Checked(BTreeMap::new())); }
    crate::stickers::leaving(b, &leaving.iter().filter(|i| i.hidden).map(|i| hex::encode(i.id)).collect::<Vec<_>>())?;
    for (id, _) in all(b)? {
        let c = match read(b, &id) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("photos: collage {id} not read, so what leaves Trash waits: {e}");
                return Ok(Checked(BTreeMap::new()));
            }
        };
        let mut to = c.clone();
        let mut of_it = Vec::new();
        for t in to.pages.iter_mut().flat_map(|p| &mut p.tiles).filter(|t| t.kept.is_none()) {
            let Some(i) = fingerprint::parse(&t.photo).and_then(|n| leaving.iter().find(|i| i.id == n)) else { continue };
            let name = entry_name(&i.id);
            match keep(b, shown.contains(&id), i, t) {
                // changed since another collage kept it: at the next pass
                Ok(entry) if of.get(&name).is_some_and(|was| *was != entry) => { stay.insert(name); }
                Ok(entry) => { of.insert(name.clone(), entry); of_it.push(name); }
                Err(e) => { eprintln!("photos: a collage has this photo, and its picture could not be kept: {e}"); stay.insert(name); }
            }
        }
        if of_it.is_empty() { continue; }
        // the record says so before the photo goes
        if let Err(e) = save(b, &id, Some(&c), &to) { eprintln!("photos: collage {id} not saved, so its photos stay: {e}"); stay.extend(of_it); }
    }
    Ok(Checked(leaving.iter().map(|i| entry_name(&i.id)).filter(|n| !stay.contains(n)).map(|n| { let was = of.remove(&n); (n, was) }).collect()))
}

/// The photos looked at, and the entry each had where a collage has it.
pub(crate) struct Checked(BTreeMap<String, Option<Vec<u8>>>);
impl Checked {
    /// Whether this may go, its entry being `now`: one put in Trash since was
    /// not looked at, and one changed since (hidden, or something covered in
    /// it) has a picture kept that is not as it is now. Each waits for the
    /// next pass.
    pub(crate) fn goes(&self, name: &str, now: impl FnOnce() -> Option<Vec<u8>>) -> bool {
        !name.starts_with("photos/e/") || match self.0.get(name) { None => false, Some(None) => true, Some(was) => now() == *was }
    }
}

/// After: a collage whose picture left Trash goes too, and the pictures it
/// alone had kept. `gone`: as `collages_gone` says.
pub(crate) fn after(b: &dyn Blobs, gone: &[String]) {
    for id in gone { if let Err(e) = leave(b, id) { eprintln!("photos: a collage's record stays: {e}"); } }
}
fn leave(b: &dyn Blobs, id: &str) -> Result<(), String> {
    let had = read(b, id)?.kept();
    let mut used = BTreeSet::new();
    for (other, _) in all(b)?.into_iter().filter(|(o, _)| o != id) { used.extend(read(b, &other)?.kept()); }
    remove(b, id)?;
    for k in had.difference(&used) { for folder in PICTURES { let _ = b.delete(&format!("{folder}{k}")); } }
    Ok(())
}

// what hides something in an edit, or is put on the photo, is in the other too
fn covers(edit: &Recipe, all: &Recipe) -> bool { all.markup.iter().all(|m| edit.markup.contains(m)) }

// the picture of one tile, kept before its photo leaves; and the entry it was
// kept of
fn keep(b: &dyn Blobs, shown_there: bool, i: &Item, t: &mut Tile) -> Result<Vec<u8>, String> {
    // as it is now: hidden on another device a moment ago, too
    let entry = b.get(&entry_name(&i.id))?;
    let i: Item = serde_json::from_slice(&entry).map_err(|_| "its entry does not read")?;
    if i.hidden && shown_there { return Err("it is Hidden, and the collage is not yet".into()); }
    let own = marks::read(b, &i)?.edits.filter(|r| !r.is_empty());
    // as the collage shows it; but what was put over the photo since, or
    // covered in it, is never left out
    let shown = t.edit.take().filter(|r| !r.is_empty());
    let (edit, another) = match (shown, own) {
        (Some(s), Some(o)) if covers(&s, &o) => (Some(s), false),
        (_, Some(o)) => (Some(o), true),
        (s, None) => (s, false),
    };
    let bare = b.get(&screen_name(&i.id))?;
    // (words in a font that did not come with the app are in the app's own here)
    let on = crate::stickers::On { b, shelf: &commonty_photos_pieces::Bare };
    let picture = match &edit { Some(r) => commonty_photos_render::edited_with(&bare, r, None, &on)?, None => bare };
    let size = commonty_photos_collage::read(&picture, u32::MAX)?;
    if another { (t.w, t.h, t.focus, t.view) = (size.width(), size.height(), (0.5, 0.5), None); t.faces.clear(); }
    let name = blake3::hash(&picture).to_hex().to_string();
    b.put(&format!("{}{name}", PICTURES[usize::from(i.hidden)]), &picture)?;
    t.kept = Some(name);
    Ok(entry)
}

/// What leaves now, as the library has it: taken from it first, so that it is
/// not held while the boxes are asked.
pub(crate) struct Leaving { leaving: Vec<Item>, shown: BTreeSet<String> }

impl Photos {
    pub(crate) fn leaving(&self, now: i64, all: bool, open: bool) -> Leaving {
        let leaving = self.lib.items.values().filter(|i| self.leaves(i, now, all, open)).cloned().collect();
        // collages with a picture that is not Hidden
        let shown = self.lib.items.values().filter(|i| !i.hidden).filter_map(|i| of(i).map(str::to_string)).collect();
        Leaving { leaving, shown }
    }
    /// The collages whose picture was among them, and that have none now.
    pub(crate) fn collages_gone(&self, l: &Leaving) -> Vec<String> {
        l.leaving.iter().filter(|i| self.lib.get(&i.id).is_none()).filter_map(of).filter(|id| self.collage_entry(id).is_none()).map(str::to_string).collect()
    }
}
