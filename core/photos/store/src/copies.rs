//! An edit saved as a copy (photos.md, Saving an edit): an entry of its own
//! with the edit, over the original's stored bytes; the picture that is shared
//! of it; and the file of its own it becomes when its original is gone.
use crate::facts::Edits;
use crate::library::{half_name, make, original, screen_name, store, Ready, Upload};
use crate::{Added, Blobs, Given, Photos, Shared};
use commonty_photos_core::{copies, exif, library::Item, recipe::Recipe};
use commonty_photos_core::pack::Size;
use commonty_photos_render::{edited_with, Renditions};
use commonty_photos_pieces::Shelf;

/// What others get of a photo with edits: a picture drawn with them. Nothing
/// that was cut away or covered is in it, nor the edit, nor the original.
pub struct Drawn {
    /// full size, a JPEG that says when the photo was taken and nothing else
    pub file: Vec<u8>,
    /// its small pictures, drawn with the edits too
    pub pictures: Renditions,
}

/// The picture to share of `i`, or none where it has no edits and its
/// original is what is shared. An error where they can't be read or drawn
/// now: then nothing of it may be shared. It reads the original and draws it,
/// so it is called with no library held. `shelf`: this device's fonts.
pub fn drawn(p: &Photos, b: &dyn Blobs, shelf: &dyn Shelf, i: &Item) -> Result<Option<Drawn>, String> { drawn_as(b, shelf, i, &p.edits(&i.id)?) }

fn drawn_as(b: &dyn Blobs, shelf: &dyn Shelf, i: &Item, e: &Edits) -> Result<Option<Drawn>, String> {
    if i.media == 1 { return Ok(None); }
    // both read one record: where only one of them is there, it changed between
    let Some(r) = &e.edits else {
        return if i.edits.is_none() { Ok(None) } else { Err("this photo's edits are changing".into()) };
    };
    if i.edits.is_none() { return Err("this photo's edits are changing".into()); }
    let original = crate::library::read_original(b, &crate::library::original(&i.content))?;
    let file = exif::with_taken(&edited_with(&original, r, None, &crate::stickers::On { b, shelf })?, i.taken, i.offset_minutes);
    Ok(Some(Drawn { pictures: commonty_photos_render::make(&file)?, file }))
}

/// The small pictures of a photo as it was taken, for a copy's own.
pub struct Pictures { screen: Vec<u8>, half: Vec<u8>, grid: Option<(Vec<u8>, Vec<u8>)> }

impl Photos {
    /// Read before `copy`, with the library held by nobody.
    pub fn copied(&self, b: &dyn Blobs, of: &[u8; 32], open: bool) -> Result<Pictures, String> {
        let grid = if self.has_tile(of) { Some((self.image(b, Size::Grid, of, open)?, self.image(b, Size::Grid2x, of, open)?)) } else { None };
        Ok(Pictures { screen: self.image(b, Size::Screen, of, open)?, half: self.image(b, Size::Half, of, open)?, grid })
    }

    /// `recipe` saved as a new photo beside `of`, which stays as it is; its
    /// id. The entry is written last: before that there is no copy.
    pub fn copy(&mut self, b: &dyn Blobs, of: &[u8; 32], recipe: &Recipe, p: Pictures, now: i64) -> Result<[u8; 32], String> {
        recipe.check()?;
        if recipe.is_empty() { return Err("there is no edit to save".into()); }
        let from = self.get(of, true).filter(|i| i.trashed.is_none()).ok_or("no such photo")?;
        let id: [u8; 32] = commonty_storage::crypto::random_bytes().map_err(|e| e.to_string())?;
        let mut item = copies::copy(from, id);
        let name = item.name.clone();
        let wrote = b.put(&screen_name(&id), &p.screen).and_then(|()| b.put(&half_name(&id), &p.half));
        item.edits = Some(recipe.clone());
        let added = match wrote {
            Ok(()) => self.commit(b, vec![Ready { name, shared: true, item, grid: p.grid }], now)?.pop(),
            Err(e) => Some(Added::Failed(e)),
        };
        match added {
            Some(Added::Entry { .. }) => Ok(id),
            other => {
                // surely not written: what was made for it goes too
                if self.facts.read(|db| crate::facts::one(db, &id).is_none()).unwrap_or(false) {
                    for n in [screen_name(&id), half_name(&id)] { let _ = b.delete(&n); }
                }
                Err(match other { Some(Added::Failed(e)) => e, _ => "the copy was not saved".into() })
            }
        }
    }

    /// Copies whose original is surely gone for good, and those with an edit of
    /// the file they were before they had their own: each is to be `write_out`.
    /// None while something of the library could not be read.
    pub fn orphans(&self) -> Vec<[u8; 32]> {
        if self.unread() > 0 { return Vec::new(); }
        let gone = |o: [u8; 32]| self.library().get(&o).is_none() && self.facts.is_gone(&o).unwrap_or(false);
        let mut all: Vec<[u8; 32]> = self.library().items.values().filter(|i| copies::original_of(i).is_some_and(gone)).map(|i| i.id).collect();
        all.extend(self.facts.redrawn().unwrap_or_default());
        all
    }
}

fn stored(b: &dyn Blobs, content: &str) -> Result<bool, String> { let name = original(content); Ok(b.list(&name)?.iter().any(|(n, _)| *n == name)) }

/// A copy whose original is gone becomes a photo by itself: the picture drawn
/// with its edit is its original from now on, and what was stored of the old
/// one goes with the photo it was of (letting.rs). Done again from the start
/// where it was cut off. Whether it was done: not where it changed meanwhile,
/// or its original is still in the library.
pub fn write_out(p: &Shared, b: &dyn Blobs, shelf: &dyn Shelf, id: &[u8; 32], now: i64) -> Result<bool, String> {
    let lib = p.read();
    // as the records have it, not as this device last looked
    let Some(was) = lib.facts.read(|db| crate::facts::one(db, id))? else { return Ok(false) };
    match copies::original_of(&was) {
        Some(of) => if !lib.facts.is_gone(&of)? { return Ok(false); },
        None => {
            if !lib.facts.redrawn()?.contains(id) { return Ok(false); }
            // gone meanwhile: the next pass puts it back, or takes the edit off (letting.rs)
            if !stored(b, &was.content)? { return Ok(false); }
        }
    }
    let (edits, kept) = (lib.edits(id)?, lib.facts.edits_as_kept(id)?);
    // from now on nothing of it shows that it was a copy: the mark that keeps it
    // out of every family library is there first, or it stays a copy
    crate::giving::gave(b, crate::giving::COPIES, &[*id])?;
    drop(lib);
    let Some(Drawn { file, .. }) = drawn_as(b, shelf, &was, &edits)? else {
        // as it was taken, or a video: the stored bytes are its own by now
        let mut lib = p.write();
        lib.again(id)?;
        if lib.get(id, true) != Some(&was) { return Ok(false); }
        lib.change_own(b, id, now, |l| { if let Some(mut i) = l.get(id).cloned() { copies::alone(&mut i); l.take(i); } Ok(()) })?;
        return Ok(true);
    };
    let stem = was.name.rsplit_once('.').map_or(was.name.as_str(), |(n, _)| n);
    let up = Upload { name: format!("{stem}.jpg"), bytes: file, from: was.from.clone(), modified: was.taken, given: Given { id: Some(*id), ..Given::default() } };
    let lib = p.read();
    let mut made = make(&lib.fp_key(), up);
    let placed = lib.place(b, &mut made)?;
    let pictures = lib.copied(b, id, true).ok();
    lib.facts.makes(id, &placed.content, now.saturating_add(86_400))?;
    drop(lib);
    let done = store(b, made, placed).and_then(|ready| {
        b.sources_done()?;
        p.write().become_own(b, &was, &kept, ready)
    });
    if let (false, Some(s)) = (done == Ok(true), pictures) {
        // the edit is still laid over the picture as it was taken
        if let Err(e) = b.put(&screen_name(id), &s.screen).and_then(|()| b.put(&half_name(id), &s.half)) { eprintln!("photos: a copy's pictures wait for its next write-out: {e}"); }
        let lib = p.read();
        for n in [screen_name(id), half_name(id)] { lib.let_go(&n); }
    }
    done
}

/// Whether anything here waits for `write_out_all`.
pub fn waiting(p: &Photos) -> bool { !p.orphans().is_empty() }

/// Every copy whose original is gone, written out, with the library held by
/// nobody and read again first. One that can't be now is done the next time.
pub fn write_out_all(p: &Shared, b: &dyn Blobs, shelf: &dyn Shelf, now: i64) -> usize {
    if let Err(e) = p.refresh(b) { eprintln!("photos: no copy is written out now: {e}"); return 0; }
    let orphans = p.read().orphans();
    orphans.iter().filter(|id| write_out(p, b, shelf, id, now).unwrap_or_else(|e| { eprintln!("photos: a copy is not a file of its own yet: {e}"); false })).count()
}

impl Photos {
    // (the small pictures go first: until the entry is written too, this is
    // found again and done again)
    fn become_own(&mut self, b: &dyn Blobs, was: &Item, edits: &[String], new: Ready) -> Result<bool, String> {
        Self::original_kept(b, &new.item.content)?;
        for n in [screen_name(&was.id), half_name(&was.id)] { self.let_go(&n); }
        if let Some((g, g2)) = new.grid {
            let month = crate::library::month_of(was);
            self.add_tiles(b, Size::Grid, month, vec![(was.id, g)])?;
            self.add_tiles(b, Size::Grid2x, month, vec![(was.id, g2)])?;
        }
        let n = new.item;
        let mut i = Item { fp: n.fp, content: n.content, bytes: n.bytes, width: n.width, height: n.height, media: n.media, name: n.name, kind: n.kind, edits: None, ..was.clone() };
        copies::alone(&mut i);
        // no film in it, nor the mark of one beside it
        i.set_moment(&Default::default());
        let wrote = self.facts.remade(was, &i, edits)?;
        self.again(&was.id)?;
        Ok(wrote)
    }
}
