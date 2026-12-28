//! Mail opened from the boxes and not saved yet: shown from the sitting's
//! memory at once, since saving it rewrites the whole list. Its copies on the
//! boxes stay until it is saved, so an app that closes meanwhile takes it in
//! again at its next look.
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use crate::lists::List;
use commonty_mail::index::{Entry, Index};
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct One {
    pub entry: Entry,
    pub raw: Arc<Vec<u8>>,
    /// its first words
    pub start: String,
    /// its sender is not checked yet (mail.rs): not to be saved before
    pub unchecked: bool,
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
/// not in it yet. The change would wait for that save anyway. One whose sender
/// is not checked yet is changed here (`lend`)
pub(crate) fn settled(d: &Device, ids: &[String]) {
    while with(d, |a| a.0.iter().any(|o| !o.unchecked && ids.contains(&o.entry.id))) {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Whether its sender is still to be checked
pub(crate) fn waits(d: &Device, id: &str) -> bool {
    with(d, |a| a.0.iter().any(|o| o.unchecked && o.entry.id == id))
}

pub(crate) fn any_waits(d: &Device) -> bool {
    with(d, |a| a.0.iter().any(|o| o.unchecked))
}

/// One more whose sender cannot be checked now, unless `most` bytes of such
/// are held already: it is on the boxes, and shown when it is checked
pub(crate) fn wait(d: &Device, one: Option<One>, most: usize) {
    let new = with(d, |a| {
        let held: usize = a.0.iter().map(|o| o.raw.len()).sum();
        let one = one.filter(|n| held + n.raw.len() <= most && !a.0.iter().any(|o| o.entry.id == n.entry.id));
        let new = one.is_some();
        a.0.extend(one);
        new
    });
    if new {
        d.tell_page("mail");
    }
}

/// Its sender is checked now and it is being saved: with what was marked of it
pub(crate) fn judged(d: &Device, id: &str) -> Option<Entry> {
    with(d, |a| a.0.iter_mut().find(|o| o.unchecked && o.entry.id == id).map(|o| {
        o.unchecked = false;
        o.entry.clone()
    }))
}

pub(crate) fn not_saved(d: &Device, ids: &[String]) {
    with(d, |a| a.0.iter_mut().filter(|o| ids.contains(&o.entry.id)).for_each(|o| o.unchecked = true));
}

/// Another device took them in meanwhile
pub(crate) fn listed(d: &Device, is: impl Fn(&str) -> bool) {
    with(d, |a| a.0.retain(|o| !o.unchecked || !is(&o.entry.id)));
}

/// Those whose sender is not checked yet put into the list for one change of
/// it, and out of it again before it is saved: `back` keeps what became of them
pub(crate) fn lend(d: &Device, index: &mut Index) -> Vec<String> {
    let all = with(d, |a| a.0.iter().filter(|o| o.unchecked).map(|o| o.entry.clone()).collect::<Vec<_>>());
    all.into_iter().filter_map(|e| { let id = e.id.clone(); index.add(e).then_some(id) }).collect()
}

pub(crate) fn out_of(index: &mut Index, lent: &[String]) -> Vec<Entry> {
    if lent.is_empty() {
        return Vec::new();
    }
    let (out, rest) = std::mem::take(&mut index.entries).into_iter().partition(|e| lent.contains(&e.id));
    index.entries = rest;
    out
}

pub(crate) fn back(d: &Device, changed: Vec<Entry>) {
    with(d, |a| for e in changed {
        if let Some(o) = a.0.iter_mut().find(|o| o.unchecked && o.entry.id == e.id) {
            o.entry = e;
        }
    });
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
    /// Whether it is in the list itself
    pub(crate) fn saved(&self, id: &str) -> bool {
        self.list.0.entries.iter().any(|e| e.id == id)
    }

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
