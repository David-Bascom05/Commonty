//! What Photos answers for a recovery contact (docs/design/recovery-contacts.md):
//! one thing for each original kept. Out: what is hidden or in Trash, what is
//! in an album kept back (kept_back.rs), and what didn't read, for then
//! nobody knows. Two entries of the same bytes are one thing, out if either
//! is hidden or kept back: the same picture would be open all the same.
use crate::photos::{library_of, Store};
use commonty_accounts_contacts::decide::{Answer, App, Thing};
use commonty_accounts_contacts::facts::{Facts, SCREEN, WHOLE};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::Sitting;
use commonty_photos_core::library::Item;
use commonty_photos_store::library::{screen_name, Photos};
use commonty_photos_store::{kept_back, Blobs};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

const ORIGINALS: &str = "photos/o";
const SCREENS: &str = "photos/s";

pub(crate) struct Answers {
    sitting: Sitting,
    looked: OnceLock<Result<Looked, String>>,
}

// the library as it was when first asked
struct Looked {
    things: BTreeMap<String, Option<Thing>>,
}

pub(crate) fn answers(device: &Device) -> Option<Box<dyn App>> {
    Some(Box::new(Answers { sitting: device.this_sitting()?, looked: OnceLock::new() }))
}

impl Answers {
    fn looked(&self) -> Result<&Looked, String> {
        self.looked.get_or_init(|| look(self.sitting.device())).as_ref().map_err(Clone::clone)
    }
}

fn look(device: &Device) -> Result<Looked, String> {
    let (b, shared) = (Store(device), library_of(device)?);
    shared.refresh(&b)?;
    let screens: BTreeSet<String> = b.list(&format!("{SCREENS}/"))?.into_iter().map(|(n, _)| n).collect();
    sorted(&shared.read(), &kept_back::albums(&b)?, &screens)
}

fn sorted(lib: &Photos, albums: &BTreeSet<String>, screens: &BTreeSet<String>) -> Result<Looked, String> {
    let (all, unread) = (lib.library(), lib.unread_names());
    // an album kept back that didn't read: what is in it now nobody can say
    if let Some(a) = albums.iter().find(|a| unread.contains(&format!("photos/a/{a}"))) {
        return Err(format!("the album {a} is kept back and doesn't read"));
    }
    let back: BTreeSet<[u8; 32]> = albums.iter().filter_map(|a| all.albums.get(a)).flat_map(|a| a.items.iter().copied()).collect();
    let mut same: BTreeMap<&str, Vec<&Item>> = BTreeMap::new();
    for i in all.items.values() {
        same.entry(&i.content).or_default().push(i);
    }
    let things = same.into_iter().map(|(content, of)| {
        let out = of.iter().any(|i| i.hidden || back.contains(&i.id) || unread.contains(&format!("photos/e/{}", hex::encode(i.id))));
        let first = of.into_iter().filter(|i| i.trashed.is_none()).min_by_key(|i| (i.taken, i.id));
        let thing = first.filter(|_| !out).map(|i| thing(i, screens));
        (content.to_string(), thing)
    });
    Ok(Looked { things: things.collect() })
}

fn thing(i: &Item, screens: &BTreeSet<String>) -> Thing {
    let kind = if i.media != 1 {
        format!("image/{}", i.kind)
    } else if i.name.to_lowercase().ends_with(".mov") {
        "video/quicktime".into()
    } else {
        "video/mp4".into()
    };
    let facts = Facts {
        title: i.name.clone(),
        at: Some(i.taken),
        kind,
        size: Some(i.bytes),
        more: i.caption.iter().filter(|c| !c.is_empty()).map(|c| ("caption".into(), c.clone())).collect(),
    };
    let mut files = vec![(WHOLE.into(), format!("{ORIGINALS}/{}", i.content))];
    files.extend(Some(screen_name(&i.id)).filter(|n| screens.contains(n)).map(|n| (SCREEN.into(), n)));
    Thing { facts: facts.encode(), files }
}

impl App for Answers {
    fn name(&self) -> &str {
        "photos"
    }
    fn answers(&self) -> bool {
        true
    }
    fn folders(&self) -> Vec<String> {
        vec![ORIGINALS.into(), SCREENS.into()]
    }
    fn things(&self) -> Result<Vec<String>, String> {
        Ok(self.looked()?.things.keys().cloned().collect())
    }
    fn says(&self, thing: &str) -> Result<Answer, String> {
        Ok(if matches!(self.looked()?.things.get(thing), Some(Some(_))) { Answer::In } else { Answer::Out })
    }
    fn thing(&self, thing: &str) -> Result<Thing, String> {
        self.looked()?.things.get(thing).cloned().flatten().ok_or_else(|| "kept back".into())
    }
}
