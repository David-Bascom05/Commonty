//! An edit saved as a copy (photos.md, Saving an edit): an entry of its own
//! with the edit, over the original's stored bytes; the picture that is shared
//! of it; and the file of its own it becomes when its original is gone.
use crate::library::{entry_name, half_name, make, mark, screen_name, store, Ready, Upload};
use crate::{joined, marks, Added, Blobs, Given, Photos, Shared};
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
pub fn drawn(b: &dyn Blobs, shelf: &dyn Shelf, i: &Item) -> Result<Option<Drawn>, String> {
    if i.media == 1 { return Ok(None); }
    // (an entry may hold less of an edit than was saved: marks.rs)
    let Some(r) = marks::read(b, i)?.edits else {
        return if i.edits.is_none() { Ok(None) } else { Err("this photo's edits do not read".into()) };
    };
    if i.edits.is_none() { return Ok(None); }
    let original = crate::library::read_original(b, &crate::library::original(&i.content))?;
    let file = exif::with_taken(&edited_with(&original, &r, None, &crate::stickers::On { b, shelf })?, i.taken, i.offset_minutes);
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
        Self::writable(b)?;
        recipe.check()?;
        if recipe.is_empty() { return Err("there is no edit to save".into()); }
        let from = self.get(of, true).filter(|i| i.trashed.is_none()).ok_or("no such photo")?;
        let id: [u8; 32] = commonty_storage::crypto::random_bytes().map_err(|e| e.to_string())?;
        let mut item = copies::copy(from, id);
        let name = item.name.clone();
        let wrote = b.put(&screen_name(&id), &p.screen).and_then(|()| b.put(&half_name(&id), &p.half))
            .and_then(|()| marks::save(b, &item, Some(recipe), &[], &[], now));
        item.edits = Some(recipe.clone().solid());
        let added = match wrote {
            Ok(()) => self.commit(b, vec![Ready { name, shared: true, item, grid: p.grid }], now)?.pop(),
            Err(e) => Some(Added::Failed(e)),
        };
        match added {
            Some(Added::Entry { .. }) => {
                if let Err(e) = marks::settle(b, &id, &[], &[], now) { eprintln!("photos: the copy's record is settled at its next save: {e}"); }
                Ok(id)
            }
            other => {
                // surely not written: what was made for it goes too
                if b.list(&entry_name(&id)).is_ok_and(|l| l.is_empty()) {
                    for n in [screen_name(&id), half_name(&id), marks::name(&id)] { let _ = b.delete(&n); }
                }
                Err(match other { Some(Added::Failed(e)) => e, _ => "the copy was not saved".into() })
            }
        }
    }

    /// Copies whose original is gone for good: each is to be `write_out`. None
    /// while something of the library could not be read: it may be there.
    pub fn orphans(&self) -> Vec<[u8; 32]> {
        if self.unread() > 0 { return Vec::new(); }
        self.library().items.values().filter(|i| copies::original_of(i).is_some_and(|o| self.library().get(&o).is_none())).map(|i| i.id).collect()
    }
}

fn there(b: &dyn Blobs, name: &str) -> Result<bool, String> { Ok(b.list(name)?.iter().any(|(n, _)| n == name)) }
fn stored(b: &dyn Blobs, content: &str) -> Result<(), String> { if there(b, &crate::library::original(content))? { Ok(()) } else { Err("this photo's original is not stored".into()) } }

/// A copy whose original is gone becomes a photo by itself: the picture drawn
/// with its edit is its original from now on, and what was stored of the old
/// one is marked to be freed once nothing needs it. Done again from the start
/// where it was cut off. Whether it was done: not where it changed meanwhile,
/// or its original is still in storage.
pub fn write_out(p: &Shared, b: &dyn Blobs, shelf: &dyn Shelf, id: &[u8; 32], now: i64) -> Result<bool, String> {
    Photos::writable(b)?;
    let entry = entry_name(id);
    // as storage has it, not as this device last looked
    let Some(before) = b.update(&entry, joined::entry, &mut |_| Ok(None))? else { return Ok(false) };
    let was: Item = serde_json::from_slice(&before).map_err(|e| e.to_string())?;
    let Some(of) = copies::original_of(&was) else { return Ok(false) };
    if !b.list(&entry_name(&of))?.is_empty() { return Ok(false); }
    let edits = marks::read(b, &was)?;
    let unchanged = |lib: &mut Photos| -> Result<bool, String> {
        let same = b.update_here(&entry, joined::entry, &mut |_| Ok(None))?.as_ref() == Some(&before) && marks::read_here(b, &was)? == edits;
        if same { lib.take_entry(was.clone()); }
        Ok(same)
    };
    // from now on nothing of it shows that it was a copy: the mark that keeps it
    // out of every family library is there first, or it stays a copy
    crate::giving::gave(b, crate::giving::COPIES, &[*id])?;
    let Some(Drawn { file, .. }) = drawn(b, shelf, &was)? else {
        // as it was taken, or a video: the stored bytes are its own by now
        let mut lib = p.write();
        if !unchanged(&mut lib)? { return Ok(false); }
        lib.change_if(b, id, now, stored, |l| { if let Some(mut i) = l.get(id).cloned() { copies::alone(&mut i); l.take(i); } Ok(()) })?;
        return Ok(true);
    };
    let stem = was.name.rsplit_once('.').map_or(was.name.as_str(), |(n, _)| n);
    let up = Upload { name: format!("{stem}.jpg"), bytes: file, from: was.from.clone(), modified: was.taken, given: Given { id: Some(*id), ..Given::default() } };
    let lib = p.read();
    let mut made = make(&lib.fp_key(), up);
    let placed = lib.place(b, &mut made)?;
    let pictures = lib.copied(b, id, true).ok();
    drop(lib);
    // marked before it is stored, for as long as no entry names it: cut off
    // here, it is freed like any other
    let own = (!placed.shared).then(|| mark(&placed.content));
    if let Some(m) = &own { b.put(m, now.to_string().as_bytes())?; }
    let done = store(b, made, placed).and_then(|ready| {
        b.sources_done()?;
        let mut lib = p.write();
        if !unchanged(&mut lib)? { return Ok(false); }
        lib.become_own(b, &was, ready, now)?;
        Ok(true)
    });
    if done == Ok(true) {
        if let Some(Err(e)) = own.map(|m| b.delete(&m)) { eprintln!("photos: a mark is taken away at the next pass: {e}"); }
    } else if let Some(s) = pictures {
        // the edit is still laid over the picture as it was taken
        if let Err(e) = b.put(&screen_name(id), &s.screen).and_then(|()| b.put(&half_name(id), &s.half)) { eprintln!("photos: a copy's pictures wait for its next write-out: {e}"); }
        let lib = p.read();
        for n in [screen_name(id), half_name(id)] { lib.let_go(&n); }
    }
    done
}

/// Whether anything here waits for `write_out_all`.
pub fn waiting(p: &Photos) -> bool { !p.orphans().is_empty() || p.library().items.values().any(|i| !copies::beside(i).is_empty()) }

/// Every copy whose original is gone, written out, with the library held by
/// nobody and read again from storage first. One that can't be now is done
/// the next time.
pub fn write_out_all(p: &Shared, b: &dyn Blobs, shelf: &dyn Shelf, now: i64) -> usize {
    if let Err(e) = p.refresh(b) { eprintln!("photos: no copy is written out now: {e}"); return 0; }
    if p.read().unread() > 0 { return 0; }
    let two: Vec<[u8; 32]> = p.read().library().items.values().filter(|i| !copies::beside(i).is_empty()).map(|i| i.id).collect();
    for id in two { if let Err(e) = one_file(p, b, &id, now) { eprintln!("photos: a copy keeps both its files for now: {e}"); } }
    let orphans = p.read().orphans();
    orphans.iter().filter(|id| write_out(p, b, shelf, id, now).unwrap_or_else(|e| { eprintln!("photos: a copy is not a file of its own yet: {e}"); false })).count()
}

// two devices left this entry with a file each: the one it has by the join
// where that is stored, or else another. The rest are marked to be freed
fn one_file(p: &Shared, b: &dyn Blobs, id: &[u8; 32], now: i64) -> Result<(), String> {
    let own = {
        let mut lib = p.write();
        let Some(i) = lib.get(id, true).cloned() else { return Ok(()) };
        let mut keep = None;
        for c in copies::contents(&i) { if keep.is_none() && there(b, &crate::library::original(c))? { keep = Some(c.to_string()); } }
        let Some(keep) = keep else { return Err("none of its files is stored".into()) };
        let Some(one) = copies::settled(&i, &keep) else { return Ok(()) };
        b.delete(&mark(&keep))?;
        let rest: Vec<&str> = copies::contents(&i).filter(|c| *c != keep).collect();
        for c in rest {
            let needed = lib.library().items.values().any(|x| x.id != *id && copies::contents(x).any(|y| y == c));
            if !needed && there(b, &crate::library::original(c))? && !there(b, &mark(c))? { b.put(&mark(c), now.to_string().as_bytes())?; }
        }
        // (no person's doing)
        lib.change_own(b, id, now, |l| { l.take(one.clone()); Ok(()) })?;
        one
    };
    // its pictures may be of the other
    if own.media == 1 || copies::original_of(&own).is_some() { return Ok(()); }
    p.add_frame(b, id, &crate::library::read_original(b, &crate::library::original(&own.content))?)
}

impl Photos {
    // (the small pictures go first: until the entry is written too, this is
    // found again and done again)
    fn become_own(&mut self, b: &dyn Blobs, was: &Item, new: Ready, now: i64) -> Result<(), String> {
        stored(b, &new.item.content)?;
        for n in [screen_name(&was.id), half_name(&was.id)] { self.let_go(&n); }
        if let Some((g, g2)) = new.grid {
            let month = crate::library::month_of(was);
            self.add_tiles(b, Size::Grid, month, vec![(was.id, g)])?;
            self.add_tiles(b, Size::Grid2x, month, vec![(was.id, g2)])?;
        }
        let at = now.max(was.changed.saturating_add(1));
        let seen = marks::read(b, was)?.unseen(&[]);
        marks::save(b, was, None, &seen, &[], at)?;
        // the old file is marked first: cut off here, this is done again, or the
        // next pass takes the mark away from what an entry still needs
        let old = &was.content;
        if !self.library().items.values().any(|i| i.id != was.id && copies::contents(i).any(|c| c == old)) { b.put(&mark(old), now.to_string().as_bytes())?; }
        let n = new.item;
        self.change_if(b, &was.id, at, stored, |l| {
            let mut i = l.get(&was.id).cloned().ok_or("no such photo")?;
            i = Item { fp: n.fp, content: n.content, bytes: n.bytes, width: n.width, height: n.height, media: n.media, name: n.name, kind: n.kind, edits: None, ..i };
            copies::alone(&mut i);
            l.take(i);
            Ok(())
        })?;
        marks::settle(b, &was.id, &seen, &[], at)?;
        Ok(())
    }
}
