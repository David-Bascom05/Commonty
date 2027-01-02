//! What follows a change to photos (docs/design/photos-after-change.md): one
//! was hidden or shown, went to Trash or came back, or is gone for good. Every
//! way in ends here with the photos it was done to, and each part of Photos
//! that keeps something of a photo has one line in `PARTS`.
use crate::photos::{library_of, Store};
use commonty_app_device::device::Device;
use commonty_photos_store::{Photos, Shared};

pub(crate) type Id = [u8; 32];

/// What was done
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Now { Hidden, Shown, Trashed, Restored, Gone }

/// What a part is told. The library stands as it is after the change, and no
/// change is held: a part may make one of its own.
pub(crate) struct After<'a> { pub device: &'a Device, pub lib: &'a Shared, pub now: Now, pub ids: &'a [Id] }

type Line = (&'static str, fn(&After) -> Result<(), String>);

/// The parts, each with its line. One that takes long goes on behind the
/// window (`Device::behind`): the person's change waits for what is here.
const PARTS: &[Line] = &[
    // first: what it hides, the others hear of
    ("the collages", crate::photos_collage::after),
    ("the glances", crate::photos_glance::after),
    ("the drafts", crate::photos_draft::after),
    ("what memories saw", crate::photos_memories::after),
    ("the looks of similar photos", crate::photos_similar::after),
    ("the text read in them", crate::photos_words::after),
    ("the family library", crate::photos_giving::after),
    ("the copies", crate::photos_saved::after),
    ("People", crate::photos_people::after),
    ("what the photos show", crate::photos_by_look::after),
    #[cfg(test)]
    ("the test", tests::told),
];

/// This was done to `ids`, and stands. One part that fails keeps no other from
/// being told.
pub(crate) fn after(device: &Device, now: Now, ids: &[Id]) {
    if ids.is_empty() { return; }
    let lib = match library_of(device) { Ok(p) => p, Err(e) => { eprintln!("photos: no part was told of a change: {e}"); return; } };
    for (part, line) in PARTS {
        let a = After { device, lib: &lib, now, ids };
        if let Err(e) = line(&a) { eprintln!("photos: {part} did not follow a change to {} photos: {e}", a.ids.len()); }
    }
}

/// The library read again: another device's changes are told like one's own.
pub(crate) fn refresh(device: &Device, p: &Shared) -> Result<(), String> { around(device, p, || p.refresh(&Store(device))) }

/// Does `f`, which changes photos and does not say which: they are found by
/// how the library stood before it. (What somebody else changes meanwhile is
/// told twice, which does no harm.)
pub(crate) fn around<T>(device: &Device, p: &Shared, f: impl FnOnce() -> T) -> T {
    let was = p.read();
    let done = f();
    for (now, ids) in between(&was, &p.read()) { after(device, now, &ids); }
    done
}

fn between(was: &Photos, now: &Photos) -> Vec<(Now, Vec<Id>)> {
    if std::ptr::eq(was.library(), now.library()) { return Vec::new(); }
    let mut all = [Now::Hidden, Now::Shown, Now::Trashed, Now::Restored, Now::Gone].map(|n| (n, Vec::new()));
    let mut add = |n: Now, id: Id| all[n as usize].1.push(id);
    for (id, old) in &was.library().items {
        let Some(new) = now.library().items.get(id) else {
            // (one that could not be read now may be there)
            if now.unread() == 0 { add(Now::Gone, old.id); }
            continue;
        };
        if old.hidden != new.hidden { add(if new.hidden { Now::Hidden } else { Now::Shown }, old.id); }
        if old.trashed.is_some() != new.trashed.is_some() { add(if new.trashed.is_some() { Now::Trashed } else { Now::Restored }, old.id); }
    }
    all.into_iter().filter(|(_, ids)| !ids.is_empty()).collect()
}

#[cfg(all(test, not(all(unix, not(target_os = "android")))))]
mod tests { pub(super) fn told(_: &super::After) -> Result<(), String> { Ok(()) } }
#[cfg(all(test, unix, not(target_os = "android")))]
#[path = "photos_after_tests.rs"]
pub(crate) mod tests;
