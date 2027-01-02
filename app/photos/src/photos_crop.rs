//! What the editor's Crop asks the device (docs/design/photos.md, Crop: the
//! spec): the lines found in a photo, and the numbers that guide lines ask for.
//! It is asked as a program asks it (photos-render, ask.rs), of an edit not
//! saved yet, and answers that edit changed. Nothing is stored.
use commonty_photos_core::recipe::Recipe;
use commonty_photos_render::ask::{ask, Seen};
use serde_json::{json, Value};

/// The edit in `action` with what its `crop` asks done to it. What is refused
/// is an answer too, in words, for the page to say over the photo.
pub fn crop(action: &Value, seen: &dyn Seen) -> Result<Value, String> {
    let mut r: Recipe = serde_json::from_value(action["recipe"].clone()).map_err(|e| e.to_string())?;
    r.check()?;
    let asked = json!({ "crop": action["crop"] });
    Ok(match ask(&mut r, asked.as_object().ok_or("say what to do")?, seen) {
        Ok(did) => json!({ "recipe": r, "did": did["crop"] }),
        Err(e) => json!({ "refused": e.strip_prefix("crop: ").unwrap_or(&e) }),
    })
}
