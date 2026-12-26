//! Mail opened from the boxes and not saved yet: shown from the sitting's
//! memory at once, since saving it rewrites the whole list. Its copies on the
//! boxes stay until it is saved, so an app that closes meanwhile takes it in
//! again at its next look.
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use crate::lists::List;
use commonty_mail::index::Entry;
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct One {
    pub entry: Entry,
    pub raw: Arc<Vec<u8>>,
    /// its first words
    pub start: String,
}

#[derive(Default)]
struct Arrived(Vec<One>);

impl OfSitting for Arrived {
    const APP: &'static str = "mail";
}

fn with<R: Default>(d: &Device, f: impl FnOnce(&mut Arrived) -> R) -> R {
    d.this_sitting().and_then(|s| s.memory(f)).unwrap_or_default()
}

pub(crate) fn show(d: &Device, new: Vec<One>) {
    if new.is_empty() {
        return;
    }
    with(d, |a| {
        a.0.retain(|o| !new.iter().any(|n| n.entry.id == o.entry.id));
        a.0.extend(new);
    });
    d.tell_page("mail");
}

/// Those are in the list now, or could not be saved
pub(crate) fn done(d: &Device, ids: &[String]) {
    with(d, |a| a.0.retain(|o| !ids.contains(&o.entry.id)));
}

/// Before the list is changed for `ids`: one of them still being saved is
/// not in it yet. The change would wait for that save anyway
pub(crate) fn settled(d: &Device, ids: &[String]) {
    while with(d, |a| a.0.iter().any(|o| ids.contains(&o.entry.id))) {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[cfg(all(test, unix))]
pub(crate) fn any(d: &Device) -> bool {
    with(d, |a| !a.0.is_empty())
}

/// The list with those it does not have, beside it: a copy of the whole list
/// with them in it takes longer the longer it is
pub(crate) fn with_list(d: &Device, list: Arc<List>) -> Seen {
    let mut new = with(d, |a| a.0.iter().map(|o| o.entry.clone()).collect::<Vec<_>>());
    if !new.is_empty() {
        new.retain(|n| !list.0.entries.iter().any(|e| e.id == n.id));
        new.sort_by(|a, b| (b.received, &b.id).cmp(&(a.received, &a.id)));
    }
    Seen { list, new }
}

/// The list as the person sees it
pub(crate) struct Seen {
    list: Arc<List>,
    new: Vec<Entry>,
}

impl Seen {
    /// Newest first
    pub(crate) fn all(&self) -> Vec<&Entry> {
        let (mut all, mut old) = (Vec::with_capacity(self.list.0.entries.len() + self.new.len()), self.list.0.entries.as_slice());
        for n in &self.new {
            let newer = old.iter().position(|e| (e.received, &e.id) < (n.received, &n.id)).unwrap_or(old.len());
            all.extend(&old[..newer]);
            all.push(n);
            old = &old[newer..];
        }
        all.extend(old);
        all
    }
}

pub(crate) fn one(d: &Device, id: &str) -> Option<One> {
    with(d, |a| a.0.iter().find(|o| o.entry.id == id).cloned())
}
