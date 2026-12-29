// The inbox index (docs/design/email.md, Reading): one entry per message the
// device has opened, kept as a sealed file in the member's storage like any
// other and synced between their devices. One inbox, with filters; search
// runs here, on the device.

use crate::member::hex;
use crate::open::{Opened, Origin};
use crate::summary::Checks;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

// one field: the side that changed it from `base`; joined when both did, or
// when there is no base
fn pick<T: Copy + PartialEq>(base: Option<T>, a: T, b: T, join: impl Fn(T, T) -> T) -> T {
    if a == b || base == Some(b) {
        a
    } else if base == Some(a) {
        b
    } else {
        join(a, b)
    }
}

/// The label of a message put away: out of the inbox, and nowhere else. A
/// label, so that it syncs and merges as they do, and a version that does not
/// know it shows the message in the inbox still. The space before it sets it
/// apart from a label a person calls "archived": what they type is trimmed
pub const ARCHIVED: &str = " archived";
/// The same for a message in the Trash. What else is known of it stands (its
/// archive, its spam mark, its labels), so that taking this off puts it back
/// where it was. A version that does not know it shows the message there still
pub const TRASHED: &str = " trash";
/// The same for one with a star, which stays where it is. A version that does
/// not know it lists it as a label
pub const STARRED: &str = " starred";

/// What `checks.dmarc` holds of unverified mail that a device of `from` signed
/// which has since been removed from their account: nobody else vouches for it.
/// Unverified mail has no checks otherwise, so a version that does not know it
/// shows the name and that it is unverified
pub const REMOVED_DEVICE: &str = "removed device";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    // the message's id, hex
    pub id: String,
    pub received: u64,
    pub from: String,
    // the address the From header holds (outside mail only), shown beside
    // the display name, never replaced by it
    #[serde(default)]
    pub from_address: String,
    pub to: String,
    pub subject: String,
    pub date: String,
    pub size: u64,
    pub checks: Checks,
    // from a member, signature checked (open.rs): end to end, and `from`
    // is their username
    pub member: bool,
    // neither the hold nor a member vouched for it (open.rs)
    #[serde(default)]
    pub unverified: bool,
    #[serde(default)]
    pub read: bool,
    // marked by the member, which trains their filter
    #[serde(default)]
    pub spam: Option<bool>,
    #[serde(default)]
    pub labels: Vec<String>,
    // blake3 of the message as opened, hex: where the device keeps it, so a
    // later message reusing the id can never stand in for this one
    #[serde(default)]
    pub hash: String,
    // sent by this account (the copy sealed to its own mail key): `to` is
    // whom it went to
    #[serde(default)]
    pub sent: bool,
    #[serde(default)]
    pub attachments: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub unread: bool,
    pub members_only: bool,
    pub label: Option<String>,
    pub to: Option<String>,
    // shown: not marked spam (or spam alone, when set)
    pub spam: bool,
    // the sent mail (or the inbox, when not set)
    pub sent: bool,
    // what was archived (or the inbox without it, when not set)
    pub archived: bool,
    // the Trash, whatever is in it, instead of all other mail
    pub trash: bool,
    // a search: the inbox, the archive and the sent mail at once, not spam
    pub everywhere: bool,
    /// one of the person's folders
    pub folder: Option<String>,
    /// all of them: what is filed in one is not in the archive
    pub folders: BTreeSet<String>,
    pub text: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    pub entries: Vec<Entry>,
}

impl Entry {
    // `username`: the member's current username, from the names table, for
    // mail from a member; the summary's From is never shown for it
    pub fn new(o: &Opened, username: Option<&str>) -> Entry {
        let s = &o.summary;
        let member = matches!(o.origin, Origin::Member(_));
        let from = match o.origin {
            Origin::Outside => s.from.clone(),
            Origin::Member(_) => username.unwrap_or_default().to_string(),
            Origin::Unverified => String::new(),
        };
        Entry {
            id: hex(&o.id),
            received: s.received,
            from,
            from_address: s.from_address.clone(),
            to: s.to.clone(),
            subject: s.subject.clone(),
            date: s.date.clone(),
            size: s.size,
            checks: s.checks.clone(),
            member,
            unverified: o.origin == Origin::Unverified,
            read: false,
            spam: None,
            labels: vec![],
            hash: blake3::hash(&o.raw).to_hex().to_string(),
            sent: false,
            attachments: 0,
        }
    }

    pub fn from_removed_device(&self) -> bool {
        self.unverified && self.checks.dmarc == REMOVED_DEVICE
    }

    // one message's entry on two sides
    fn merge(base: Option<&Entry>, a: Entry, b: Entry) -> Entry {
        // what the message is does not change; where two entries differ in
        // it, one vouched for wins over one rebuilt from the message alone
        let identity = |e: &Entry| {
            let mut e = e.clone();
            (e.read, e.spam, e.labels, e.attachments) = (false, None, vec![], 0);
            (e.unverified, serde_json::to_vec(&e).unwrap_or_default())
        };
        let mut out = if identity(&a) <= identity(&b) { a.clone() } else { b.clone() };
        out.read = pick(base.map(|e| e.read), a.read, b.read, |x, y| x || y);
        // None < spam < not spam
        let rank = |s: Option<bool>| s.map_or(0, |spam| if spam { 1 } else { 2 });
        out.spam = pick(base.map(|e| e.spam), a.spam, b.spam, |x, y| if rank(x) >= rank(y) { x } else { y });
        out.attachments = a.attachments.max(b.attachments);
        out.labels = a.labels.iter().chain(&b.labels).cloned().collect();
        out.labels.sort();
        out.labels.dedup();
        out.labels.retain(|l| {
            let had = base.map(|e| e.labels.contains(l));
            pick(had, a.labels.contains(l), b.labels.contains(l), |x, y| x || y)
        });
        out
    }

    pub fn archived(&self) -> bool {
        self.labels.iter().any(|l| l == ARCHIVED)
    }

    pub fn trashed(&self) -> bool {
        self.labels.iter().any(|l| l == TRASHED)
    }

    pub fn starred(&self) -> bool {
        self.labels.iter().any(|l| l == STARRED)
    }

    /// Which of the person's `folders` it is filed in: archived, under the
    /// folder's name as a label, which an older app shows it as. One at most:
    /// two devices filing it at once leave it in the first by name
    pub fn folder<'a>(&self, folders: &'a BTreeSet<String>) -> Option<&'a str> {
        if !self.archived() || self.sent {
            return None;
        }
        self.labels.iter().filter_map(|l| folders.get(l)).min().map(String::as_str)
    }

    /// Whether a list with this filter shows it
    pub fn matches(&self, f: &Filter) -> bool {
        let text = |t: &str| {
            let t = t.to_lowercase();
            self.subject.to_lowercase().contains(&t)
                || self.from.to_lowercase().contains(&t)
                || self.from_address.contains(&t)
        };
        (!f.unread || !self.read)
            && (!f.members_only || self.member)
            && f.label.as_ref().is_none_or(|l| self.labels.contains(l))
            && f.to.as_ref().is_none_or(|a| &self.to == a)
            && self.trashed() == f.trash
            && (f.trash || self.stands_in(f))
            && f.text.as_deref().is_none_or(text)
    }

    // the folder asked for, of what is not in the Trash
    fn stands_in(&self, f: &Filter) -> bool {
        if f.folder.is_some() {
            return self.spam != Some(true) && self.folder(&f.folders) == f.folder.as_deref();
        }
        // what the member sent is no spam, whatever was marked of it
        (self.spam == Some(true) && !self.sent) == f.spam
            // (what the member sent can have a star, and stands with the rest)
            && (f.everywhere || self.sent == f.sent || f.label.as_deref() == Some(STARRED))
            // one label's or one address's mail is all of it
            && (f.everywhere || f.sent || f.spam || (!f.archived && (f.label.is_some() || f.to.is_some())) || (self.archived() == f.archived && !(f.archived && self.folder(&f.folders).is_some())))
    }
}

impl Index {
    // newest first; a message already in the index is not added twice
    pub fn add(&mut self, e: Entry) -> bool {
        if self.entries.iter().any(|x| x.id == e.id) {
            return false;
        }
        let at = self
            .entries
            .iter()
            .position(|x| (x.received, &x.id) < (e.received, &e.id))
            .unwrap_or(self.entries.len());
        self.entries.insert(at, e);
        true
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.id == id)
    }

    pub fn list(&self, f: &Filter) -> Vec<&Entry> {
        self.entries.iter().filter(|e| e.matches(f)).collect()
    }

    pub fn unread(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| !e.read && e.spam != Some(true) && !e.archived() && !e.trashed())
            .count()
    }

    // Two devices' indexes, merged, when what they were made from is not
    // known: every message either saw, read if read on either, "not spam"
    // over "spam", the labels of both
    pub fn merge(&mut self, other: &Index) {
        *self = Index::merge3(None, self, other);
    }

    // Two sides made from `base`, merged: a field one side changed is taken,
    // so a mark taken off stays off; one both changed is joined as above.
    // The same either way round, and merging a result with its sides again
    // changes nothing. A message is never dropped for being missing from a
    // side: no release can delete an entry, and a list that lost some was a
    // list not read
    pub fn merge3(base: Option<&Index>, a: &Index, b: &Index) -> Index {
        let by_id = |i: &Index| -> HashMap<String, Entry> {
            i.entries.iter().map(|e| (e.id.clone(), e.clone())).collect()
        };
        let was = base.map(by_id).unwrap_or_default();
        let mut all = by_id(a);
        for (id, theirs) in by_id(b) {
            match all.remove(&id) {
                Some(mine) => all.insert(id.clone(), Entry::merge(was.get(&id), mine, theirs)),
                None => all.insert(id, theirs),
            };
        }
        let mut entries: Vec<Entry> = all.into_values().collect();
        for e in &mut entries {
            e.labels.sort();
            e.labels.dedup();
        }
        entries.sort_by(|x, y| (y.received, &y.id).cmp(&(x.received, &x.id)));
        Index { entries }
    }

    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    pub fn decode(b: &[u8]) -> Option<Index> {
        serde_json::from_slice(b).ok()
    }
}
