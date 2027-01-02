//! Reading the text in photos (docs/design/photos.md, Text in photos): the
//! photo that is open (`now`), a step of the one background look at pictures
//! (`Step`), and a picture the editor has (`lines`). What reads is the
//! device's, for every app (app/reading); what is read is kept by photos_words.rs.
use crate::photos_words::{keep, picture, wanting, KEY};
use commonty_ai_reading::{Point, Text};
use commonty_app_device::device::Device;
pub use commonty_app_reading::Blind;
use commonty_app_reading::Reader;
use commonty_photos_core::library::Item;
use std::sync::Arc;

type Id = [u8; 32];

/// So many photos are kept at once: a stop loses no more
const KEEP: usize = 64;

/// Whether the model is on its way: who waits for a text may ask again
pub(crate) fn getting(device: &Device) -> bool { commonty_app_reading::of(device).is_ok_and(|r| r.getting()) }

/// Whether text can be read here now. Asking begins nothing
pub fn reads(device: &Device) -> bool { commonty_app_reading::of(device).and_then(|r| r.here()).unwrap_or(false) }

/// The switch is off: nothing reads, and what was fetched goes
pub(crate) fn forget(device: &Device) -> Result<(), String> { commonty_app_reading::of(device)?.forget() }

/// Text's step of the background look at the library, in the form People's
/// has: the runner says when, and gives each photo's picture once to all steps
pub struct Step {
    /// the hash its text is kept under
    pub model: String,
    by: Arc<Reader>,
    made: Vec<(Item, Text)>,
}

impl Step {
    /// None: switched off, or the model is not here yet, and then it is being fetched
    pub fn begin(device: &Device) -> Result<Option<Step>, String> {
        if !crate::photos_switches::on(device, KEY) { return Ok(None); }
        let by = commonty_app_reading::of(device)?;
        Ok(if by.ready()? { Some(Step { model: commonty_app_reading::model()?, by, made: Vec::new() }) } else { None })
    }

    /// The photos it has not read, the newest first. Never one that is hidden or in Trash, and no video
    pub fn wants(&self, device: &Device) -> Result<Vec<Id>, String> {
        let mut all = wanting(device, &self.model)?;
        all.retain(|i| !self.made.iter().any(|(m, _)| m.id == *i));
        Ok(all)
    }

    /// One photo's screen picture, with its edits; `item`: the photo as it was
    /// when that was taken (photos_words.rs, `picture`, gives both). False when
    /// it gave way, to `go_on` or to a picture that is open: it is read another
    /// time. One that cannot be read is done too: it is not tried for ever
    pub fn look(&mut self, device: &Device, item: Item, w: usize, h: usize, rgb: &[u8], go_on: &dyn Fn() -> bool) -> Result<bool, String> {
        // switched off since it began: the model, which is gone, is not fetched again for it
        if !crate::photos_switches::on(device, KEY) { return Err("Text in photos is off".into()); }
        let read = self.by.behind(w, h, rgb, go_on);
        self.take(device, item, read)
    }

    fn take(&mut self, device: &Device, item: Item, read: Result<Option<Text>, Blind>) -> Result<bool, String> {
        let done = match read {
            Ok(None) => return Ok(false),
            Err(Blind::Gone(e)) => return Err(e),
            Err(Blind::Coming) => return Err("The model is not here".into()),
            Ok(Some(text)) => { self.made.push((item, text)); Ok(true) }
            Err(Blind::Picture(e)) => { self.made.push((item, Text::default())); Err(e) }
        };
        if self.made.len() >= KEEP { self.keep(device)?; }
        done
    }

    /// What was read goes to storage. Called too when the runner stops or gives way
    pub fn keep(&mut self, device: &Device) -> Result<(), String> {
        if self.made.is_empty() { return Ok(()); }
        keep(device, &self.model, &self.made)?;
        self.made.clear();
        Ok(())
    }
}

/// The photo that is open, read now: true when it was. Another one opened
/// meanwhile, the switch or a lock ends it
pub(crate) fn now(device: &Device, id: &Id) -> Result<bool, String> {
    let number = commonty_app_reading::of(device)?.opens();
    let Some(mut step) = Step::begin(device)? else { return Ok(false) };
    let Some(p) = picture(device, id)? else { return Ok(false) };
    let read = step.by.read(number, p.width as usize, p.height as usize, &p.rgb);
    let read = step.take(device, p.item, read);
    step.keep(device)?;
    read
}

/// The corners of each line in a picture the editor has open, read now: their
/// places in it from 0 to 1, as the lines kept have them. Nothing of it is kept
pub fn lines(device: &Device, rgb: &commonty_photos_render::RgbImage) -> Result<Vec<[Point; 4]>, String> {
    match commonty_app_reading::of(device)?.first(rgb.width() as usize, rgb.height() as usize, rgb.as_raw(), &|| true) {
        Ok(text) => Ok(text.ok_or("locked")?.lines.into_iter().map(|l| l.corners).collect()),
        Err(Blind::Coming) => Err(if getting(device) { "What reads text is being fetched. Try again in a moment" } else { "Text is found in pictures on Linux first" }.into()),
        Err(Blind::Picture(e) | Blind::Gone(e)) => Err(e),
    }
}

// on the test device, which is unix-only
#[cfg(all(test, unix))]
#[path = "e2e_reader.rs"]
mod tests;
