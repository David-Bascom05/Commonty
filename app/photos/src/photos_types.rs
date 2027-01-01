//! What a photo's kind of file changes in the app (photos-types.md)
use commonty_photos_render::{source, taken, Photo};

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
}
