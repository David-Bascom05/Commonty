//! The messages' texts, for a question the person asks of their own things
//! (docs/design/ai.md, Your data in chat). Those of the search's index on this
//! device: no box is asked.
use crate::lists;
use crate::mail::{last_list, message_file};
use crate::texts;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::Said;
use commonty_mail::index::Entry;
use std::collections::{HashMap, HashSet};

/// The last read first (hooks.rs, `texts`): archived and sent ones too, but no spam
pub(crate) fn texts(d: &Device, wanted: Option<&HashSet<String>>, take: &mut dyn FnMut(Said<'_>) -> bool) -> Result<(), String> {
    let (list, _) = lists::here(d, &last_list(d, &d.account_key()?))?;
    let all: HashMap<&str, &Entry> = list.all().into_iter().filter(|e| (e.sent || e.spam != Some(true)) && wanted.is_none_or(|w| w.contains(&e.id))).map(|e| (e.id.as_str(), e)).collect();
    // a deleted one stays in the list
    let c = d.read_copy()?;
    let mut on = true;
    texts::each(d, &|id| all.contains_key(id), &mut |id, text| {
        if let Some(e) = all.get(id).filter(|e| on && c.resolve(&message_file(e)).is_ok()) {
            let from = if e.from.is_empty() { &e.from_address } else { &e.from };
            on = take(Said { id, title: &e.subject, text: &format!("From {from} to {}, {}\n{text}", e.to, e.date) });
        }
        on
    });
    Ok(())
}
