//! Pages kept on this device (docs/design/pages.md, On each device). The words
//! of every page are here anyway; what is kept are the files put into them.
//! Pages says which stored files a page has, the device brings and keeps them
//! (docs/design/storage.md, Kept on this device).
use crate::{Docs, PagesExt};
use commonty_app_device::device::Device;
use serde_json::json;
use std::collections::BTreeSet;

/// `all`: every page of the person's own; else a page, with the pages inside it
pub(crate) fn kept_files(device: &Device, id: &str) -> Result<Option<Vec<String>>, String> {
    // opens Pages where nothing has yet
    device.pages(&json!({ "do": "behind" }))?;
    let s = device.this_sitting().ok_or("locked")?;
    let pages = s.memory(|d: &mut Docs| {
        let o = d.0.as_mut().ok_or("locked")?;
        // else a page not read yet would be let go of as gone
        if o.pages.behind() { return Err(o.pages.why_behind()); }
        Ok(o.pages.kept_pages(id))
    }).ok_or("locked")??;
    let Some(pages) = pages else { return Ok(None) };
    let mut files = BTreeSet::new();
    // the documents are held for one page at a time: an edit gets in between
    for p in pages { s.memory(|d: &mut Docs| d.0.as_ref().map(|o| files.extend(o.pages.all_files_of(&p)))).ok_or("locked")?.ok_or("locked")?; }
    // one its device has not sent yet is no file: the look after the next sync has it
    let c = device.read_copy()?;
    Ok(Some(files.into_iter().filter(|f| c.resolve(f).is_ok()).collect()))
}
