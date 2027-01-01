//! One thing done to many photos at once (docs/design/photos.md, Everyday
//! use): to Trash and back, a favourite or not, hidden or not,
//! archived or not. Each photo is
//! changed by the store's own call for one, so what a deletion is and how
//! long it is kept are the store's alone. Used by the page and by programs.
use commonty_photos_store::shared::Shared;
use commonty_photos_core::library::Item;
use commonty_photos_store::library::Blobs;

type Id = [u8; 32];

/// The most photos in one request.
pub const MOST: usize = 1000;
// changed with the library held, then it is let go for what the screen reads
const AT_ONCE: usize = 16;

/// What can be done to many
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What { Trash, Restore, Favourite(bool), Hide(bool), Archive(bool) }

impl What {
    /// As the page says it.
    pub fn of(what: &str, on: bool) -> Result<What, String> {
        match what { "trash" => Ok(What::Trash), "restore" => Ok(What::Restore), "favourite" => Ok(What::Favourite(on)), "hide" => Ok(What::Hide(on)), "archive" => Ok(What::Archive(on)), _ => Err("that cannot be done to many photos".into()) }
    }
    /// What takes it back from a photo it changed.
    pub(crate) fn back(self) -> What {
        match self { What::Trash => What::Restore, What::Restore => What::Trash, What::Favourite(on) => What::Favourite(!on), What::Hide(on) => What::Hide(!on), What::Archive(on) => What::Archive(!on) }
    }
    // it is so already
    fn so(self, i: &Item) -> bool {
        match self { What::Trash => i.trashed.is_some(), What::Restore => i.trashed.is_none(), What::Favourite(on) => i.favourite == on, What::Hide(on) => i.hidden == on, What::Archive(on) => i.archived() == on }
    }
}

/// Those changed, which are not those asked for where it was so already, and
/// what stopped it before the last: what was done stays done, and is said
#[derive(Debug, Default)]
pub struct Did { pub changed: Vec<Id>, pub error: Option<String> }

/// Do it to each of `ids`, in their order. Refused whole, with nothing
/// changed, when one of them may not be seen (`shown`: Hidden is open) or
/// they are too many.
pub fn many(p: &Shared, b: &dyn Blobs, what: What, ids: &[Id], now: i64, shown: bool) -> Result<Did, String> {
    if ids.len() > MOST { return Err(format!("at most {MOST} photos at once")); }
    let lib = p.read();
    lib.check(ids, shown)?;
    // the two never mix: what is hidden is in no archive
    if matches!(what, What::Archive(_)) && ids.iter().any(|i| lib.get(i, shown).is_some_and(|x| x.hidden)) { return Err("a hidden photo is not archived".into()); }
    drop(lib);
    Ok(each(p, b, what, ids, now))
}

/// The same to photos already known to be the asker's to change.
pub(crate) fn each(p: &Shared, b: &dyn Blobs, what: What, ids: &[Id], now: i64) -> Did {
    let mut did = Did::default();
    for some in ids.chunks(AT_ONCE) {
        let mut lib = p.write();
        for i in some {
            // (gone meanwhile, with Trash emptied: nothing to do)
            if lib.library().get(i).is_none_or(|x| what.so(x)) { continue; }
            // with what is shown as part of it
            let one = lib.change_all(b, i, now, |l, i| match what {
                What::Trash => l.trash(i, now),
                What::Restore => l.restore(i),
                What::Favourite(on) => l.favourite(i, on),
                What::Hide(on) => l.hide(i, on),
                What::Archive(on) => l.archive(i, on),
            });
            if let Err(e) = one { did.error = Some(e); return did; }
            did.changed.push(*i);
        }
    }
    did
}
