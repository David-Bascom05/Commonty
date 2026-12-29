//! What a phone of the account sent while it was locked, filed into the
//! library by any device that is unlocked (docs/design/add-key.md, "Filing
//! in"). Each pass takes every upload one step on, by what storage says of it
//! and nothing kept here, so one that stops anywhere is gone on with:
//!
//! - on the account's list of those filed in: its parts are let go;
//! - in the library: put on the list, once the photo was read back from the
//!   boxes;
//! - neither: its parts brought here, still sealed, a sync, the list looked at
//!   again, and then added as a phone's backup adds.
use crate::photos::{library_of, used_here, Bring};
#[allow(unused_imports)]
use crate::prelude::*;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_photos_store::library::{Given, ReadSeek, Upload, BIG};
use commonty_photos_store::Added;
use commonty_storage::client::filing::{By, Drops, Fetched, Filed, Waiting, Whole};
use commonty_storage::dropped::Header;
use commonty_storage::keys::Key;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

/// Brought here and added together, with one sync for all of them: so many
/// files, or as large
const MOST: usize = 16;
const MOST_BYTES: u64 = 512 << 20;

#[derive(Default)]
struct Filing {
    // one pass at a time in a sitting; the last one's ends at its next file
    under_way: bool,
    // which photo each upload became in this sitting: its own, or one whose
    // bytes were there already
    became: BTreeMap<(Key, [u8; 16]), [u8; 32]>,
}
impl OfSitting for Filing {
    const APP: &'static str = "photos";
}

struct Turn<'a>(&'a Sitting);
impl Drop for Turn<'_> {
    fn drop(&mut self) { self.0.memory(|f: &mut Filing| f.under_way = false); }
}

/// The photo's id, the same on every device that files the item in
pub(crate) fn photo_id(w: &Waiting) -> [u8; 32] {
    let mut h = blake3::Hasher::new_derive_key("commonty photos phone upload v1");
    h.update(&w.adder).update(&w.item);
    *h.finalize().as_bytes()
}

fn folder(w: &Waiting) -> String { format!("{}-{}", hex::encode(w.adder), hex::encode(w.item)) }

/// What photos_filing.rs adds to the device
pub trait PhotosFilingExt {
    fn photos_file_in(&self);
}

impl PhotosFilingExt for Device {
    fn photos_file_in(&self) {
        eprintln!("photos: scratch: file in: unlocked {:?}, used {}, sitting {}", self.photos_unlocked(), used_here(self), self.this_sitting().is_some());
        if self.photos_unlocked().is_err() || !used_here(self) { return; }
        let Some(sitting) = self.this_sitting() else { return };
        if sitting.memory(|f: &mut Filing| std::mem::replace(&mut f.under_way, true)) != Some(false) { return; }
        let _turn = Turn(&sitting);
        if let Err(e) = pass(self, &sitting) { eprintln!("photos: a phone's uploads wait for the next look: {e}"); }
    }
}

struct Here { w: Waiting, head: Header, got: Arc<Fetched> }

// what a step leaves to do, for all uploads together
enum Next {
    Nothing,
    // read back from the boxes: to be put on the list
    Listed(Waiting, Whole),
    Add(Box<Here>),
}

fn pass(d: &Device, sitting: &Sitting) -> Result<(), String> {
    let going = || sitting.now() && d.photos_unlocked().is_ok();
    let drops = d.with_client(|c| Ok(c.drops()))?;
    // a removed device's are not trusted to be photos
    eprintln!("photos: scratch: asking the boxes");
    let found = drops.waiting();
    eprintln!("photos: scratch: {} wait, {} of devices here", found.len(), found.iter().filter(|w| matches!(w.from, By::Device(_))).count());
    let all: Vec<Waiting> = found.into_iter().filter(|w| matches!(w.from, By::Device(_))).collect();
    let dir = d.dir.join("photos").join("filing");
    tidy(&dir, &all);
    let (mut batch, mut size) = (Vec::new(), 0);
    let mut whole = Vec::new();
    let mut bad = 0;
    for w in all {
        if !going() { return Ok(()); }
        match step(d, sitting, &drops, &w, &dir) {
            Ok(Next::Nothing) => eprintln!("photos: scratch: a step, nothing to add"),
            Ok(Next::Listed(w, back)) => { eprintln!("photos: scratch: one read back"); whole.push((w, back)); }
            Ok(Next::Add(here)) => { eprintln!("photos: scratch: one brought here"); size += here.head.len; batch.push(*here); }
            // one that can't be read stays where it is and holds back no other
            Err(e) => { bad += 1; if bad == 1 { eprintln!("photos: an upload is not filed in yet: {e}"); } }
        }
        if batch.len() >= MOST || size >= MOST_BYTES {
            add(d, sitting, std::mem::take(&mut batch), &dir)?;
            size = 0;
        }
    }
    // after all of them were read back: the first one listed has to go up, and
    // until then nothing more counts as being at the boxes
    for (w, back) in whole {
        if !going() { return Ok(()); }
        d.by("photos").with_client_mut_bg(|c| c.note_in(&w.adder, w.ends, w.item, &back).map(|_| ()).map_err(|e| d.write_failed(e)))?;
    }
    if batch.is_empty() || !going() { Ok(()) } else { add(d, sitting, batch, &dir) }
}

fn filed(d: &Device, adder: &Key) -> Result<Filed, String> { d.with_client(|c| c.filed(adder).map_err(|e| e.to_string())) }

// one upload a step on, or what is left to do for it
fn step(d: &Device, sitting: &Sitting, drops: &Drops, w: &Waiting, dir: &Path) -> Result<Next, String> {
    if filed(d, &w.adder)?.items.contains_key(&w.item) {
        if let Some(leave) = d.with_client(|c| c.may_clear(&w.adder, &w.item).map_err(|e| e.to_string()))? { drops.clear(&leave); }
        return Ok(Next::Nothing);
    }
    let became = sitting.memory(|f: &mut Filing| f.became.get(&(w.adder, w.item)).copied()).ok_or("locked")?;
    let kept = library_of(d)?.read().kept_in(&became.unwrap_or_else(|| photo_id(w)));
    match (kept, became) {
        (Some(files), _) => {
            // on its way up still: the next look finds it there
            Ok(d.with_client(|c| c.read_back(&files).map_err(|e| e.to_string()))?.map_or(Next::Nothing, |back| Next::Listed(w.clone(), back)))
        }
        // added in this sitting and gone from the library since: left as it is
        (None, Some(_)) => Ok(Next::Nothing),
        (None, None) => {
            let headers = drops.headers(w);
            let head = d.with_client(|c| c.open_upload(w, &headers).map_err(|e| e.to_string()))?;
            let got = Arc::new(drops.fetch(&head, &dir.join(folder(w))).map_err(|e| e.to_string())?);
            Ok(Next::Add(Box::new(Here { w: w.clone(), head, got })))
        }
    }
}

// Another device may have filed one in, and the person deleted the photo,
// since its parts were asked for: a sync first, and the list as it is then
fn add(d: &Device, sitting: &Sitting, batch: Vec<Here>, dir: &Path) -> Result<(), String> {
    eprintln!("photos: scratch: a sync before adding");
    d.sync_now().ok_or("another sync is under way")??;
    eprintln!("photos: scratch: synced");
    crate::photos::read_again(d);
    eprintln!("photos: scratch: read again");
    // the open library draws them, however far this comes
    struct Tell<'a>(&'a Device);
    impl Drop for Tell<'_> {
        fn drop(&mut self) { self.0.tell_page("photos"); }
    }
    let _tell = Tell(d);
    for Here { w, head, got } in batch {
        if !sitting.now() { return Ok(()); }
        if !filed(d, &w.adder)?.items.contains_key(&w.item) {
            let about = &head.about;
            let mut up = Upload { name: about.name.clone(), bytes: vec![], from: Some("Backed up from a phone".into()),
                modified: i64::try_from(about.time).unwrap_or(0), given: Given { id: Some(photo_id(&w)), ..Given::default() } };
            let one = if head.len < BIG {
                std::io::Read::read_to_end(&mut got.open(), &mut up.bytes).map_err(|e| e.to_string())?;
                Bring::Whole(up)
            } else {
                let from = got.clone();
                Bring::Parts(Box::new(move || Ok(Box::new(from.open()) as Box<dyn ReadSeek>)), up)
            };
            match d.photos_bring_with(vec![one], true)?.0.pop().ok_or("nothing added")?.0 {
                Added::Entry { id, .. } => { eprintln!("photos: scratch: added"); sitting.memory(|f: &mut Filing| f.became.insert((w.adder, w.item), id)); }
                Added::Failed(e) => return Err(e.rsplit(": ").next().unwrap_or_default().into()),
            }
        }
        done_with(&dir.join(folder(&w)));
    }
    Ok(())
}

// the sealed parts brought here for uploads that no longer wait
fn tidy(dir: &Path, waiting: &[Waiting]) {
    let all = match std::fs::read_dir(dir) {
        Ok(all) => all,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => return eprintln!("photos: a phone's sealed parts are not looked through: {e}"),
    };
    let names: std::collections::BTreeSet<String> = waiting.iter().map(folder).collect();
    for e in all.flatten() {
        if !names.contains(&*e.file_name().to_string_lossy()) { done_with(&e.path()); }
    }
}

fn done_with(folder: &Path) {
    if let Err(e) = std::fs::remove_dir_all(folder) {
        if e.kind() != std::io::ErrorKind::NotFound { eprintln!("photos: a phone's sealed parts are left on the disk: {e}"); }
    }
}
