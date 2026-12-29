//! The words of the person's own pages, for a question the person asks of
//! their own things (docs/design/ai.md, Your data in chat): no shared
//! section's.
use crate::{Docs, PagesExt};
use commonty_app_device::device::Device;
use commonty_app_device::hooks::Said;
use serde_json::json;
use std::collections::HashSet;

/// hooks.rs, `texts`
pub(crate) fn texts(device: &Device, wanted: Option<&HashSet<String>>, take: &mut dyn FnMut(Said<'_>) -> bool) -> Result<(), String> {
    // opens Pages where nothing has yet
    device.pages(&json!({ "do": "behind" }))?;
    let s = device.this_sitting().ok_or("locked")?;
    let pages = s.memory(|d: &mut Docs| d.0.as_ref().map(|o| o.pages.own())).ok_or("locked")?.ok_or("locked")?;
    for (id, title) in pages.into_iter().filter(|(id, _)| wanted.is_none_or(|w| w.contains(id))) {
        // the documents are held for one page at a time: an edit gets in between
        let Some(text) = s.memory(|d: &mut Docs| d.0.as_ref().and_then(|o| o.pages.words_of(&id))).ok_or("locked")? else { continue };
        if !take(Said { id: &id, title: &title, text: &text }) { break; }
    }
    Ok(())
}
