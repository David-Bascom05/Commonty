//! People's step of the background look at the library (docs/design/photos.md,
//! Search by what is in a photo: one runner for all of Photos, which calls
//! this). The runner says when, gives each photo's screen picture once to all
//! steps, and gives way to the person; here is which photos People still
//! wants, what is made of one, and when a newly chosen model takes over. So:
//! `begin`, then `photos_people_model::eyes(device, &step.model)` (none: not
//! now), then `look` for each of `wants`, and `keep` at the end.
use crate::photos::{library_of, Store};
use commonty_ai_faces::{models, Face};
use commonty_app_device::device::Device;
use commonty_photos_core::library::entry;
use commonty_photos_people::shown::Found;
use commonty_photos_people::{clothes, Photo, Place};
use commonty_photos_store::people;
use std::collections::{BTreeMap, BTreeSet};

type Id = [u8; 32];

/// What finds faces and makes their numbers: the model's process (commonty_ai_device::worker), or a test's stand-in
pub trait Eyes {
    /// The hash its numbers are kept under
    fn id(&self) -> &str;
    fn look(&mut self, w: usize, h: usize, rgb: &[u8]) -> Result<Vec<Face>, Blind>;
}

/// Why a picture was not looked at
#[derive(Debug)]
pub enum Blind {
    /// this one cannot be: the next may
    Photo(String),
    /// nothing looks any more (a lock, no memory for the model): the photo is still to be looked at
    Gone(String),
}

/// So many photos are kept at once: a stop loses no more
const KEEP: usize = 64;

pub struct Step {
    /// the model that looks: the one chosen last
    pub model: String,
    /// it is to take over from the one in use when it has seen all
    next: bool,
    done: BTreeSet<Photo>,
    made: BTreeMap<u32, Vec<(Photo, Vec<Found>)>>,
}

impl Step {
    /// None: the person switched People off
    pub fn begin(device: &Device) -> Result<Option<Step>, String> {
        if !crate::photos_switches::on(device, crate::photos_people::KEY) { return Ok(None); }
        let b = Store(device);
        let m = match people::model(&b)? {
            Some(m) => m,
            None => {
                let first = models::all().into_iter().next().ok_or("there is no model")?;
                people::choose(&b, &first.file.sha256, None, commonty_app_device::device::now() as i64)?;
                people::model(&b)?.ok_or("the model chosen was not kept")?
            }
        };
        let (model, next) = m.next.map_or((m.using, false), |n| (n, true));
        Ok(Some(Step { done: people::looked(&b, &model)?, model, next, made: BTreeMap::new() }))
    }

    /// The photos it has not seen, the newest first. Never one that is hidden or in Trash, and no video
    pub fn wants(&self, device: &Device) -> Result<Vec<Id>, String> {
        let lib = library_of(device)?;
        let lib = lib.read();
        let mut all: Vec<_> = lib.timeline().into_iter().filter(|i| !i.hidden && i.media != 1 && !self.done.contains(&hex::encode(i.id))).map(|i| (i.taken, i.id)).collect();
        all.sort_unstable_by(|a, b| b.cmp(a));
        Ok(all.into_iter().map(|(_, id)| id).collect())
    }

    /// One photo's screen picture. One that cannot be looked at is done too: it stops nothing, and is not tried for ever
    pub fn look(&mut self, device: &Device, id: &Id, w: usize, h: usize, rgb: &[u8], eyes: &mut dyn Eyes) -> Result<(), String> {
        if eyes.id() != self.model { return Err("another model has been chosen".into()); }
        let seen = match eyes.look(w, h, rgb) {
            Err(Blind::Gone(e)) => return Err(e),
            Err(Blind::Photo(e)) => Err(e),
            Ok(f) => Ok(f),
        };
        let photo = hex::encode(id);
        // asked again: it may have been hidden while it was looked at
        let Some(month) = library_of(device)?.read().get(id, false).filter(|i| !i.hidden && i.trashed.is_none()).map(|i| entry(i).month()) else { return Ok(()) };
        let found = seen.as_ref().map_or_else(|_| Vec::new(), |f| f.iter().map(|f| found(f, w, h, rgb)).collect());
        self.done.insert(photo.clone());
        self.made.entry(month).or_default().push((photo, found));
        if self.made.values().map(Vec::len).sum::<usize>() >= KEEP { self.keep(device)?; }
        seen.map(|_| ())
    }

    /// What was made goes to storage. Called too when the runner stops or gives way
    pub fn keep(&mut self, device: &Device) -> Result<(), String> {
        if !crate::photos_switches::on(device, crate::photos_people::KEY) { self.made.clear(); return Ok(()); }
        let b = Store(device);
        let some = !self.made.is_empty();
        while let Some((month, photos)) = self.made.pop_first() {
            if let Err(e) = people::keep(&b, &self.model, month, &photos) {
                self.made.insert(month, photos);
                return Err(e);
            }
        }
        if self.next && self.wants(device)?.is_empty() {
            people::take_over(&b, &self.model, commonty_app_device::device::now() as i64)?;
            self.next = false;
        }
        if some {
            // one hidden between the look and here
            crate::photos_people::sweep(device)?;
            crate::photos_people::again(device);
        }
        Ok(())
    }
}

fn found(f: &Face, w: usize, h: usize, rgb: &[u8]) -> Found {
    let place = Place { x: f.place.x, y: f.place.y, w: f.place.w, h: f.place.h };
    Found { clothes: clothes::under(rgb, w, h, &place), place, clear: f.clear, numbers: f.numbers.clone() }
}
