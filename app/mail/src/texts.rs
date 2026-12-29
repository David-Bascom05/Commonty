//! The messages' texts as a search reads them, on this device alone
//! (docs/design/email.md, A large mailbox; docs/design/search.md): a
//! message's own file leaves the device once the boxes have it, and a search
//! would fetch every one again. No message is fetched for them; what is lost
//! or damaged is read from the messages again.
use crate::asked::Asked;
use commonty_app_device::device::Device;
use commonty_app_device::shelf::{self, Kept, Shelf, Shelved};
use commonty_app_device::sitting::OfSitting;
use commonty_app_core::message::FILES;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// kept of one message: what a longer one says after that is looked for in
/// the message itself
const LONGEST: usize = 64 << 10;

pub(crate) struct Mail;

impl Shelved for Mail {
    const APP: &'static str = "mail";
    const FOLDER: &'static str = "mail-search";
    const SEALED: &'static str = "commonty mail search 1";
}

/// Those of `ids` it has not
pub(crate) fn unknown<'a>(d: &Device, ids: impl Iterator<Item = &'a str>) -> HashSet<&'a str> {
    shelf::of::<Mail>(d).map(|s| ids.filter(|id| !s.has(id)).collect()).unwrap_or_default()
}

/// Texts read, by message: here from now on
pub(crate) fn add(d: &Device, read: &BTreeMap<String, String>) {
    let Some(s) = shelf::of::<Mail>(d) else { return };
    shelf::add::<Mail>(d, read.iter().filter(|(id, _)| !s.has(id)).map(|(id, text)| {
        // the files' names first: a long text does not cut them off
        let text = text.split_once(FILES).map_or(Cow::from(text), |(text, files)| format!("{files}\n{text}").into());
        let mut cut = text.len().min(LONGEST);
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        Kept { id: id.as_str().into(), text: text[..cut].to_lowercase(), whole: cut == text.len() }
    }).collect());
}

/// Behind the window: the deleted messages' texts go
pub(crate) fn tidy(d: &Device, deleted: &BTreeSet<String>) {
    shelf::tidy::<Mail>(d, &|id| deleted.contains(id));
}

/// Each text of those `wanted`, the last read first, until `take` says no
pub(crate) fn each(d: &Device, wanted: &dyn Fn(&str) -> bool, take: &mut dyn FnMut(&str, &str) -> bool) {
    let Some(shelf) = shelf::of::<Mail>(d) else { return };
    let mut on = true;
    for part in (0..shelf.parts()).rev() {
        if on && shelf.ids_in(part).any(|id| wanted(id)) {
            shelf.each(part, &mut |id, text| {
                if on && wanted(id) {
                    on = take(id, text);
                }
            });
        }
    }
}

/// This device is no longer the account's: the texts go, and their key
pub(crate) fn remove(d: &Device) {
    shelf::remove::<Mail>(d);
}

/// A search for some words, from the newest message on: a part is read when a
/// message in it is asked for, and what was found is kept for the next page
#[derive(Clone, Default)]
pub(crate) struct Search {
    asked: Asked,
    shelf: Option<Shelf>,
    // the words each message says, a bit each
    hits: HashMap<Arc<str>, u32>,
    // by part: looked through, and whether it could be read
    done: Vec<Option<bool>>,
}

#[derive(Default)]
struct Last(Search);

impl OfSitting for Last {
    const APP: &'static str = "mail";
}

impl Search {
    pub(crate) fn of(d: &Device, asked: &Asked) -> Search {
        let shelf = shelf::of::<Mail>(d);
        let last = d.this_sitting().and_then(|s| s.memory(|l: &mut Last| std::mem::take(&mut l.0))).unwrap_or_default();
        let turn = |s: &Option<Shelf>| s.as_ref().map(Shelf::turn);
        let mut now = if last.asked == *asked && turn(&last.shelf) == turn(&shelf) { last } else { Search { asked: asked.clone(), ..Default::default() } };
        now.done.resize(shelf.as_ref().map_or(0, Shelf::parts), None);
        now.shelf = shelf;
        now
    }

    /// Whether the message says these words, a bit each; None when only the
    /// message can tell
    pub(crate) fn says(&mut self, id: &str, words: u32) -> Option<bool> {
        let shelf = self.shelf.as_ref()?;
        let (n, whole) = shelf.place(id)?;
        let done = self.done.get_mut(n)?;
        if done.is_none() {
            let (hits, asked) = (&mut self.hits, &self.asked);
            *done = Some(shelf.each(n, &mut |id, t| {
                let said = asked.bits(|w| t.contains(w));
                if said != 0 {
                    hits.insert(id.clone(), said);
                }
            }).is_some());
        }
        if self.hits.get(id).is_some_and(|said| said & words == words) { Some(true) } else { (*done == Some(true) && whole).then_some(false) }
    }

    pub(crate) fn keep(self, d: &Device) {
        if let Some(s) = d.this_sitting() {
            s.memory(|l: &mut Last| l.0 = self);
        }
    }
}
