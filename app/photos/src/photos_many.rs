//! One thing done to many photos at once (docs/design/photos.md, Everyday
//! use): to Trash and back, a favourite or not, hidden or not. Each photo is
//! changed by the store's own call for one, so what a deletion is and how
//! long it is kept are the store's alone. Used by the page, for one photo too,
//! by programs and by an import; what follows is photos_after.rs.
use crate::photos::Store;
use crate::photos_after::{after, Now};
use commonty_app_device::device::Device;
use commonty_photos_store::shared::Shared;
use commonty_photos_core::library::Item;

type Id = [u8; 32];

/// The most photos in one request.
pub const MOST: usize = 1000;
// changed with the library held, then it is let go for what the screen reads
const AT_ONCE: usize = 16;

/// What can be done to many
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What { Trash, Restore, Favourite(bool), Hide(bool) }

impl What {
    /// As the page says it.
    pub fn of(what: &str, on: bool) -> Result<What, String> {
        match what { "trash" => Ok(What::Trash), "restore" => Ok(What::Restore), "favourite" => Ok(What::Favourite(on)), "hide" => Ok(What::Hide(on)), _ => Err("that cannot be done to many photos".into()) }
    }
    /// What takes it back from a photo it changed.
    pub(crate) fn back(self) -> What {
        match self { What::Trash => What::Restore, What::Restore => What::Trash, What::Favourite(on) => What::Favourite(!on), What::Hide(on) => What::Hide(!on) }
    }
    fn now(self) -> Option<Now> {
        match self { What::Trash => Some(Now::Trashed), What::Restore => Some(Now::Restored), What::Hide(on) => Some(if on { Now::Hidden } else { Now::Shown }), What::Favourite(_) => None }
    }
    // it is so already
    fn so(self, i: &Item) -> bool {
        match self { What::Trash => i.trashed.is_some(), What::Restore => i.trashed.is_none(), What::Favourite(on) => i.favourite == on, What::Hide(on) => i.hidden == on }
    }
}

/// Those changed, which are not those asked for where it was so already, and
/// what stopped it before the last: what was done stays done, and is said
#[derive(Debug, Default)]
pub struct Did { pub changed: Vec<Id>, /** shown as part of those, and changed with them */ pub parts: Vec<Id>, pub error: Option<String> }

/// Do it to each of `ids`, in their order. Refused whole, with nothing
/// changed, when one of them may not be seen (`shown`: Hidden is open) or
/// they are too many.
pub fn many(device: &Device, p: &Shared, what: What, ids: &[Id], now: i64, shown: bool) -> Result<Did, String> {
    if ids.len() > MOST { return Err(format!("at most {MOST} photos at once")); }
    p.read().check(ids, shown)?;
    Ok(each(device, p, what, ids, now))
}

/// The same to photos already known to be the asker's to change.
/// No change of the library is held by who calls it.
pub(crate) fn each(device: &Device, p: &Shared, what: What, ids: &[Id], now: i64) -> Did {
    let did = change(device, p, what, ids, now);
    // (also where it stopped half way: what was done stays done)
    if let Some(now) = what.now() { after(device, now, &[&did.changed[..], &did.parts].concat()); }
    did
}

fn change(device: &Device, p: &Shared, what: What, ids: &[Id], now: i64) -> Did {
    let b = &Store(device);
    let mut did = Did::default();
    for some in ids.chunks(AT_ONCE) {
        let mut lib = p.write();
        for i in some {
            // (gone meanwhile, with Trash emptied: nothing to do)
            if lib.library().get(i).is_none_or(|x| what.so(x)) { continue; }
            // a Live Photo's film goes with its picture, and is told of too
            let parts = if what.now().is_some() { lib.library().parts(i) } else { Vec::new() };
            let one = lib.change_all(b, i, now, |l, i| match what {
                What::Trash => l.trash(i, now),
                What::Restore => l.restore(i),
                What::Favourite(on) => l.favourite(i, on),
                What::Hide(on) => l.hide(i, on),
            });
            if let Err(e) = one { did.error = Some(e); return did; }
            did.changed.push(*i);
            did.parts.extend(parts);
        }
    }
    did
}
