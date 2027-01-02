//! What a photo's kind of file changes in the app (photos-types.md)
use commonty_app_device::device::Device;
use commonty_photos_core::{developed::{self as way, Look}, library::Item, recipe::Recipe};
use commonty_photos_render::{developed, source, taken, Copy, Deep, Photo, Renditions};
use std::sync::Arc;

// kinds that may hold more than the screen's picture of them has
const MORE: &[&str] = &["avif", "heic", "heif", "jxl", "tif", "tiff", "dng", "nef", "cr2", "cr3", "arw", "raf", "orf", "rw2", "rwl", "pef", "srw"];
// the screen's picture on its longer side
const SCREEN: u32 = 2560;

/// The photo the editor draws its tools on: one of those from its original,
/// so that it shows what the export will be, and every other, or one whose
/// original is not to be had, from the screen's picture. `whole` is the
/// original's size.
pub(crate) fn for_editor(name: &str, whole: (u32, u32), original: impl FnOnce() -> Result<Vec<u8>, String>, screen: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<Photo, String> {
    let more = name.rsplit_once('.').is_some_and(|(_, e)| MORE.contains(&e.to_ascii_lowercase().as_str()));
    if more { if let Ok(photo) = original().and_then(|o| taken(&o, Some(SCREEN))) { return Ok(photo); } }
    Ok(Photo::of(&source(&screen()?)?, whole))
}

/// What an edit is drawn and saved as: a raw file's says its look
/// (photos-core, developed.rs). `saved`: the edit it has now.
pub(crate) fn with_look(i: &Item, edit: Option<Recipe>, saved: Option<&Recipe>) -> Option<Recipe> { if i.media == 2 { way::with_look(edit, saved) } else { edit } }

/// A raw file about to have an edit, or another, gets the pictures the edit is
/// made on, developed with its look, and is shown by those from now on. `held`:
/// the editor's photo, if it is open on it. Without them (the boxes out of reach) the edit is saved all the same,
/// shown on its camera's picture, and the next one asks again.
pub(crate) fn develop(device: &Device, id: &[u8; 32], edit: Option<&Recipe>, held: Option<Arc<Photo>>) {
    let look = Look::of(edit);
    let b = crate::photos::Store(device);
    let done = || {
        let p = crate::photos::library_of(device)?;
        let item = p.read().get(id, true).cloned().ok_or("no such photo")?;
        let original = || { let at = p.read().original_at(id, true)?; commonty_photos_store::library::read_original(&b, &at) };
        let Some(made) = to_develop(&item, edit.is_some(), look, held, original)? else { return Ok(()) };
        p.add_developed(&b, id, &made, look, commonty_app_device::device::now() as i64)
    };
    if let Err(e) = done() { let e: String = e; eprintln!("photos: a raw file still shows its camera's picture: {e}"); }
}

// None for what is developed so already, is no raw file, or is one that is not
// read here: its camera's picture stays. One never edited is not developed for
// being left without an edit
fn to_develop(i: &Item, edited: bool, look: Look, held: Option<Arc<Photo>>, original: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<Option<Renditions>, String> {
    if i.media != 2 || i.developed() == Some(look) || !edited && i.developed().is_none() { return Ok(None); }
    let photo = match held { Some(p) => p, None => Arc::new(taken(&original()?, Some(SCREEN))?) };
    developed(&photo, look).transpose()
}

/// The screen's picture an edit is tried on, where the one kept of a raw file
/// was developed with another look than the edit's
pub(crate) fn tried(i: &Item, edit: &Recipe, kept: impl FnOnce() -> Result<Vec<u8>, String>, original: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    let look = Look::of(Some(edit));
    if i.media != 2 || i.developed().unwrap_or(Look::Camera) == look { return kept(); }
    match developed(&taken(&original()?, Some(SCREEN))?, look) { Some(made) => Ok(made?.screen), None => kept() }
}

/// The original zoomed into, as it is shown without an edit
pub(crate) fn deep(i: &Item, original: &[u8]) -> Result<Deep, String> {
    match i.developed() { Some(look) => Deep::developed(original, look), None => Deep::open(original) }
}

/// Which of the two a raw file shows, in one word for the page; none for others
pub(crate) fn raw_shows(i: &Item, original: &[u8]) -> Option<&'static str> {
    (i.media == 2).then(|| if i.developed().is_some() { "developed" } else if commonty_photos_render::can_develop(original).is_ok() { "camera" } else { "unread" })
}

/// Microsoft's page for the extension a Windows needs to read HEIC
/// (photos-types.md), in its Store and, where that is not there, in the browser
pub const HEVC_STORE: [&str; 2] = ["ms-windows-store://pdp/?ProductId=9NMZLZ57R3T7", "https://apps.microsoft.com/detail/9NMZLZ57R3T7"];

/// What this system lacks to show a photo, in one word for the page
pub(crate) fn needs(i: &Item) -> Option<&'static str> { (i.kind == "heic" && commonty_photos_render::needs_hevc()).then_some("hevc") }

/// A copy of a photo a program asked for: another type, size, or developed
pub(crate) struct Asked { copy: Copy, ending: &'static str }

/// None where the file itself is asked for; a video is always that
pub(crate) fn asked(i: &Item, what: &str, format: Option<&str>, side: Option<u32>) -> Result<Option<Asked>, String> {
    // (one developed is a copy, and every other photo is there already)
    let developed = what == "developed" && i.media == 2;
    if i.media == 1 || !developed && format.is_none() && side.is_none() { return Ok(None); }
    let (format, ending) = commonty_photos_render::format(format.unwrap_or("jpeg")).ok_or("no such format")?;
    Ok(Some(Asked { copy: Copy { format, side, developed }, ending }))
}

impl Asked {
    pub(crate) fn made(&self, i: &Item, original: &[u8], edit: Option<&Recipe>) -> Result<Vec<u8>, String> {
        let file = commonty_photos_render::copy(original, edit, &self.copy)?;
        // (when it was taken, in the one kind that has a place for it here)
        Ok(if self.ending == "jpg" { commonty_photos_core::exif::with_taken(&file, i.taken, i.offset_minutes) } else { file })
    }
    pub(crate) fn name(&self, name: &str, what: &str, edited: bool) -> String {
        let stem = name.rsplit_once('.').map_or(name, |(n, _)| n);
        let more = if edited { "-edited" } else if what == "developed" && self.copy.developed { "-developed" } else { "" };
        format!("{stem}{more}.{}", self.ending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_photos_core::{recipe::Recipe, tools::Tool};

    #[test]
    fn the_editor_draws_on_the_original_of_a_kind_that_holds_more() {
        let bright = include_bytes!("../../../core/photos/types/tests/files/pq.jxl").to_vec();
        let screen = || Ok(commonty_photos_render::make(&bright)?.screen);
        let mut r = Recipe::default();
        r.set("exposure", Some(Tool::new(1, serde_json::json!({ "amount": -5.0 }))));
        let seen = |name: &str, original: Result<Vec<u8>, String>| for_editor(name, (48, 32), || original, screen).unwrap().draw(&r).unwrap().get_pixel(8, 8).0[0];
        // 49 times as bright as white, and only white on the screen's picture
        assert!(seen("a.JXL", Ok(bright.clone())) > 200);
        assert!(seen("a.jxl", Err("no way to the boxes".into())) < 60);
        assert!(seen("a.jxl", Ok(b"not a picture".to_vec())) < 60);
        // every other is not read whole for it
        assert!(seen("a.jpg", Ok(bright.clone())) < 60);
    }

    #[test]
    fn a_program_is_given_the_type_and_size_it_asks_for() {
        let id = "01".repeat(32);
        let item = |media: u8| -> Item { serde_json::from_value(serde_json::json!({ "id": id, "fp": id, "content": "", "taken": 1_700_000_000, "bytes": 1, "width": 120, "height": 80, "media": media, "name": "a.b.NEF", "kind": "nef" })).unwrap() };
        // the file itself, where nothing else is asked, and always for a video
        assert!(asked(&item(0), "original", None, None).unwrap().is_none() && asked(&item(0), "edited", None, None).unwrap().is_none());
        assert!(asked(&item(0), "developed", None, None).unwrap().is_none());
        assert!(asked(&item(1), "original", Some("png"), Some(20)).unwrap().is_none());
        assert!(asked(&item(0), "original", Some("bmp"), None).is_err());

        let file = commonty_photos_render::sample(120, 80, 40);
        let small = asked(&item(0), "edited", None, Some(60)).unwrap().unwrap();
        let turned = Recipe { turns: 1, ..Recipe::default() };
        let made = small.made(&item(0), &file, Some(&turned)).unwrap();
        assert_eq!((source(&made).unwrap().dimensions(), small.name("a.b.NEF", "edited", true)), ((40, 60), "a.b-edited.jpg".into()));
        assert_eq!(commonty_photos_core::exif::read(&made).taken, Some(1_700_000_000), "it sorts beside its photo");
        let raw = asked(&item(2), "developed", Some("tiff"), None).unwrap().unwrap();
        assert_eq!(raw.name("a.b.NEF", "developed", false), "a.b-developed.tif");
        assert!(raw.made(&item(2), &file, None).is_ok());
        assert_eq!(asked(&item(2), "original", Some("jpeg"), None).unwrap().unwrap().name("a.NEF", "original", false), "a.jpg");
    }
}
