//! What Photos answers for a recovery contact (docs/design/recovery-contacts.md).
//! A contact gets what the person would show: a photo as it is, or, when it
//! has edits, a picture drawn with them, a file of its own. The original of an
//! edited photo is out, unless the person lets originals in (kept_back.rs).
//! Out as well: what is hidden or in Trash, what is kept back or in an album
//! that is, and what didn't read, for then nobody knows. Entries of the same
//! bytes go together: if one is hidden, kept back or edited, its original is out.
use crate::photos::{edited_file, edited_name, library_of, Store, MOST_ON_A_PHONE};
use commonty_accounts_contacts::decide::{Answer, App, Thing};
use commonty_accounts_contacts::facts::{Facts, SCREEN, WHOLE};
use commonty_app_device::device::{now, Device};
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_photos_core::kept;
use commonty_photos_core::library::Item;
use commonty_photos_core::recipe::Recipe;
use commonty_photos_store::kept_back::{self, KeptBack};
use commonty_photos_store::library::{read_original, screen_name, Photos};
use commonty_photos_store::{marks, Blobs};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const ORIGINALS: &str = "photos/o";
const SCREENS: &str = "photos/s";
/// Pictures drawn with a photo's edits, for the contact alone
const DRAWN: &str = "photos/contact";
/// How long one pass draws before the rest waits for the next
const AT_ONCE: Duration = Duration::from_secs(30);

pub(crate) struct Answers {
    sitting: Sitting,
    looked: OnceLock<Result<Looked, String>>,
}

// the library as it was when first asked
struct Looked {
    things: BTreeMap<String, Option<Thing>>,
    // every picture there should be, by its file, and what it is drawn from
    pictures: BTreeMap<String, (Item, Recipe)>,
}

// what can't be drawn here: not tried again until the next unlock
#[derive(Default)]
struct Cant(BTreeSet<String>);
impl OfSitting for Cant {
    const APP: &'static str = "photos";
}

// what the person did to a photo
enum Edit {
    None,
    Drawn(Recipe),
    // something, and what it shows can't be said
    Unknown,
}

pub(crate) fn answers(device: &Device) -> Option<Box<dyn App>> {
    Some(Box::new(Answers { sitting: device.this_sitting()?, looked: OnceLock::new() }))
}

impl Answers {
    fn looked(&self) -> Result<&Looked, String> {
        self.looked.get_or_init(|| look(self.sitting.device())).as_ref().map_err(Clone::clone)
    }
}

fn names(b: &dyn Blobs, folder: &str) -> Result<BTreeSet<String>, String> {
    Ok(b.list(&format!("{folder}/"))?.into_iter().map(|(n, _)| n).collect())
}

fn look(device: &Device) -> Result<Looked, String> {
    let (b, shared) = (Store(device), library_of(device)?);
    shared.refresh(&b)?;
    let (noted, files) = (names(&b, "photos/marks")?, names(&b, SCREENS)?.into_iter().chain(names(&b, DRAWN)?).collect());
    let back = kept_back::read(&b)?;
    // the library is let go before the edits are read
    let items: Vec<Item> = shared.read().library().items.values().filter(|i| i.edits.is_some() || noted.contains(&format!("photos/marks/{}", hex::encode(i.id)))).cloned().collect();
    let edits = items.into_iter().map(|i| (i.id, edit(&b, &i))).collect();
    let all = shared.read();
    sorted(&all, &back, &edits, &files)
}

fn edit(b: &dyn Blobs, i: &Item) -> Edit {
    let Ok(e) = marks::read(b, i) else { return Edit::Unknown };
    match e.edits.filter(|r| !r.is_empty()) {
        Some(r) if i.media != 1 => Edit::Drawn(r),
        // a video's can't be drawn; and edits another device or version saved
        // that don't show here may hide what this one would hand over
        Some(_) => Edit::Unknown,
        None if i.edits.is_some() || e.made.is_some() || !e.apart.is_empty() => Edit::Unknown,
        None => Edit::None,
    }
}

// its file: another one for another edit, so that an older picture, which may
// show what is covered now, leaves the space with its key
fn picture_name(i: &Item, r: &Recipe) -> Result<String, String> {
    let said = serde_json::to_vec(&(&i.content, r)).map_err(|e| e.to_string())?;
    Ok(format!("{DRAWN}/{}-{}", hex::encode(i.id), hex::encode(&blake3::hash(&said).as_bytes()[..16])))
}

fn sorted(lib: &Photos, back: &KeptBack, edits: &BTreeMap<[u8; 32], Edit>, files: &BTreeSet<String>) -> Result<Looked, String> {
    let (all, unread) = (lib.library(), lib.unread_names());
    // an album kept back that didn't read: what is in it now nobody can say
    if let Some(a) = back.albums.iter().find(|a| unread.contains(&format!("photos/a/{a}"))) {
        return Err(format!("the album {a} is kept back and doesn't read"));
    }
    let in_album: BTreeSet<[u8; 32]> = back.albums.iter().filter_map(|a| all.albums.get(a)).flat_map(|a| a.items.iter().copied()).collect();
    let mut same: BTreeMap<&str, Vec<&Item>> = BTreeMap::new();
    for i in all.items.values() {
        same.entry(&i.content).or_default().push(i);
    }
    let mut l = Looked { things: BTreeMap::new(), pictures: BTreeMap::new() };
    for (content, of) in same {
        let out = of.iter().any(|i| {
            let id = hex::encode(i.id);
            i.hidden || in_album.contains(&i.id) || back.photos.contains(&id) || unread.contains(&format!("photos/e/{id}"))
        });
        let edited = of.iter().any(|i| !matches!(edits.get(&i.id), None | Some(Edit::None)));
        let shown: Vec<&Item> = of.into_iter().filter(|i| i.trashed.is_none()).collect();
        for &i in shown.iter().filter(|_| !out) {
            let Some(Edit::Drawn(r)) = edits.get(&i.id) else { continue };
            let file = picture_name(i, r)?;
            // not drawn yet: out until it is
            let thing = files.contains(&file).then(|| picture(i, &file));
            l.things.insert(file[DRAWN.len() + 1..].into(), thing);
            l.pictures.insert(file, (i.clone(), r.clone()));
        }
        let first = shown.into_iter().min_by_key(|i| (i.taken, i.id));
        let whole = first.filter(|_| !out && (!edited || back.originals)).map(|i| thing(i, files));
        l.things.insert(content.to_string(), whole);
    }
    Ok(l)
}

fn more(i: &Item) -> BTreeMap<String, String> {
    i.caption.iter().filter(|c| !c.is_empty()).map(|c| ("caption".into(), c.clone())).collect()
}

fn picture(i: &Item, file: &str) -> Thing {
    let facts = Facts { title: edited_name(&i.name), at: Some(i.taken), kind: "image/jpeg".into(), size: None, more: more(i) };
    Thing { facts: facts.encode(), files: vec![(WHOLE.into(), file.into())] }
}

// the pictures that are missing drawn, those not wanted any more deleted.
// Whether some are left for the next pass
fn draw(s: &Sitting, l: &Looked) -> Result<bool, String> {
    let (b, start) = (Store(s.device()), Instant::now());
    let there = names(&b, DRAWN)?;
    for old in there.iter().filter(|n| !l.pictures.contains_key(*n)) {
        b.delete(old)?;
    }
    for (file, (i, r)) in l.pictures.iter().filter(|(n, _)| !there.contains(*n)) {
        if s.memory(|c: &mut Cant| c.0.contains(file)).ok_or("locked")? {
            continue;
        }
        if start.elapsed() > AT_ONCE {
            return Ok(true);
        }
        let drawn = if i.bytes > MOST_ON_A_PHONE {
            Err("too large to draw".to_string())
        } else {
            // not had now: asked for again the next time the app is asked
            let Ok(original) = read_original(&b, &format!("{ORIGINALS}/{}", i.content)) else { continue };
            edited_file(i, &original, r)
        };
        match drawn {
            Ok(jpeg) => b.put(file, &kept::keep(&jpeg, &[]))?,
            Err(e) => {
                eprintln!("photos: no picture with its edits for a recovery contact: {e}");
                s.memory(|c: &mut Cant| c.0.insert(file.clone())).ok_or("locked")?;
            }
        }
    }
    Ok(false)
}

fn thing(i: &Item, files_there: &BTreeSet<String>) -> Thing {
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
        more: more(i),
    };
    let mut files = vec![(WHOLE.into(), format!("{ORIGINALS}/{}", i.content))];
    files.extend(Some(screen_name(&i.id)).filter(|n| files_there.contains(n)).map(|n| (SCREEN.into(), n)));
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
        vec![ORIGINALS.into(), SCREENS.into(), DRAWN.into()]
    }
    fn prepare(&self) -> Result<bool, String> {
        let d = self.sitting.device();
        let b = Store(d);
        // what an older app, or another device's change, takes out of an album
        // kept back stays kept back too
        let (shared, back) = (library_of(d)?, kept_back::read(&b)?);
        shared.refresh(&b)?;
        let held: Vec<[u8; 32]> = {
            let lib = shared.read();
            let albums = &lib.library().albums;
            back.albums.iter().filter_map(|a| albums.get(a)).flat_map(|a| a.items.iter().copied()).filter(|i| !back.photos.contains(&hex::encode(i))).collect()
        };
        if !held.is_empty() {
            kept_back::photos(&b, &held, true, now() as i64)?;
        }
        draw(&self.sitting, &look(d)?)
    }
    fn nobody(&self) -> Result<(), String> {
        let b = Store(self.sitting.device());
        names(&b, DRAWN)?.iter().try_for_each(|n| b.delete(n))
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
