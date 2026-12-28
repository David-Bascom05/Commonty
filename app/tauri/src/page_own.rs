//! A photo of the person's Photos, or a file of their Files, that stands in a page other
//! people see (docs/design/pages.md, Files of a page): the page gets a copy of its own, for
//! nobody else reaches the person's Photos and Files
use commonty_app_device::device::{persons_file, Device};
use commonty_app_pages::prelude::*;
use commonty_app_photos::photos::{session_token, PhotosExt};
use serde_json::{json, Value};

/// The copy, for the line that asked: `photo` or `file` in the action says of what
pub(crate) fn take(d: &Device, a: &Value) -> Result<Value, String> {
    let page = a["page"].as_str().ok_or("no page")?;
    if let Some(id) = a["photo"].as_str() {
        // as large as the screen shows it
        let (bytes, mime, shown) = d.photo_bytes(&format!("/{}/s/{id}", session_token(d)?))?;
        if !shown { return Err("A hidden photo cannot be put into a page other people see".into()); }
        return d.page_file_add(page, if mime == "image/png" { "photo.png" } else { "photo.jpg" }, &mut bytes.as_slice());
    }
    let name = a["file"].as_str().ok_or("no file")?;
    let c = d.read_copy()?;
    let mut from = c.reader(&persons_file(&c, name)?).map_err(|e| e.to_string())?;
    d.page_file_add(page, name.rsplit('/').next().unwrap_or(name), &mut from)
}

/// Before one's own page is shared: every photo and file of the person's in it, and in the
/// pages inside it, gets its copy. One that is not to be had now stays as it is
pub(crate) fn before_share(d: &Device, page: &str) -> Result<(), String> {
    for l in d.page_loose(page)? {
        let copy = match take(d, &l) { Ok(c) => c, Err(e) => { eprintln!("pages: not copied into the page: {e}"); continue } };
        let set = |key: &str, value: Value| json!({ "do": "set_prop", "block": l["block"], "key": key, "value": value });
        let mut edits = vec![set("name", copy["name"].clone()), set("size", copy["size"].clone())];
        if l["file"].is_string() { edits.push(set("namespace", Value::Null)); }
        d.pages(&json!({ "do": "edit", "page": l["page"], "edits": edits }))?;
    }
    Ok(())
}
