//! Mail's two files every device writes, the inbox list and the spam filter:
//! read with every version merged, written over what was read, and the list's
//! one-time repair (docs/design/email.md, Reading).
use crate::mail::{message_file, spam_text, FILTER, INDEX};
use commonty_app_core::message;
use commonty_app_core::spam;
use commonty_mail::index::{Entry, Index};
use commonty_mail::summary::Checks;
use commonty_storage::client::Client;
use commonty_storage::merged::{self, Mergeable, Merged};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// how many of the list's older versions the repair looks through before it
/// rebuilds what is left from the messages themselves
const HISTORY: usize = 200;

#[derive(Clone)]
pub(crate) struct List(Index);

impl Mergeable for List {
    fn decode(b: &[u8]) -> Option<List> {
        Index::decode(b).map(List)
    }
    fn encode(&self) -> Vec<u8> {
        self.0.encode()
    }
    fn merge(base: Option<&List>, a: &List, b: &List) -> List {
        List(Index::merge3(base.map(|x| &x.0), &a.0, &b.0))
    }
}

#[derive(Clone)]
pub(crate) struct Training(spam::Filter);

impl Mergeable for Training {
    fn decode(b: &[u8]) -> Option<Training> {
        spam::Filter::read(b).map(Training)
    }
    fn encode(&self) -> Vec<u8> {
        self.0.encode()
    }
    fn merge(base: Option<&Training>, a: &Training, b: &Training) -> Training {
        Training(spam::Filter::merge3(base.map(|x| &x.0), &a.0, &b.0))
    }
}

fn kept(path: &str, e: commonty_storage::Error) -> String {
    format!("{path} cannot be read right now ({e}); it is kept as it is, so try again once this device has synced")
}

/// The list and what it was read from, to write over
pub(crate) fn read_index(c: &Client) -> Result<(Index, Merged<List>), String> {
    let r: Merged<List> = merged::read(c, INDEX).map_err(|e| kept(INDEX, e))?;
    if r.unread > 0 {
        eprintln!("mail: {} other copies of the list cannot be read yet", r.unread);
    }
    Ok((r.value.clone().map(|l| l.0).unwrap_or_default(), r))
}

pub(crate) fn write_index(c: &mut Client, from: &Merged<List>, index: &Index) -> Result<(), String> {
    merged::write(c, INDEX, from, &List(index.clone())).map(drop).map_err(|e| e.to_string())
}

pub(crate) fn read_filter(c: &Client) -> Result<(spam::Filter, Merged<Training>), String> {
    let r: Merged<Training> = merged::read(c, FILTER).map_err(|e| kept(FILTER, e))?;
    Ok((r.value.clone().map(|f| f.0).unwrap_or_default(), r))
}

pub(crate) fn write_filter(c: &mut Client, from: &Merged<Training>, filter: &spam::Filter) -> Result<(), String> {
    merged::write(c, FILTER, from, &Training(filter.clone())).map(drop).map_err(|e| e.to_string())
}

pub(crate) fn filter_of(c: &Client) -> Result<spam::Filter, String> {
    Ok(read_filter(c)?.0)
}

/// The list as shown: merged, without the messages the member deleted
pub(crate) fn index_of(c: &Client) -> Result<Index, String> {
    let mut index = read_index(c)?.0;
    let gone = c.deleted_under("mail/");
    if !gone.is_empty() {
        index.entries.retain(|e| !gone.contains(&message_file(e)));
    }
    Ok(index)
}

/// Both files' conflict copies folded in. One that cannot be read is left
/// for a later time; only the list's failing stops the caller
pub(crate) fn settle(c: &mut Client) -> Result<(), String> {
    if let Err(e) = merged::settle::<Training>(c, FILTER) {
        eprintln!("mail: the spam filter is left as it is: {e}");
    }
    merged::settle::<List>(c, INDEX).map(drop).map_err(|e| kept(INDEX, e))
}

/// The repair, once after the update, and again whenever the list holds
/// fewer messages than it did (an older release wrote over one it could not
/// read). `marker` keeps how many it held. Not on every look: a message's
/// file can arrive before the list naming it does, and that one is new mail.
/// `listed`: how many the list holds now. Whether it wrote the list
pub(crate) fn repair_when_due(c: &mut Client, marker: &Path, me: &str, listed: usize) -> bool {
    let held: Option<usize> = std::fs::read_to_string(marker).ok().and_then(|s| s.trim().parse().ok());
    let (mut now, mut wrote) = (listed, false);
    if held.is_none_or(|held| now < held) {
        match repair(c, me) {
            Ok(done) => {
                wrote = done.restored > 0;
                if wrote {
                    eprintln!("mail: {} messages put back in the list", done.restored);
                }
                if !done.complete {
                    return wrote;
                }
                now += done.restored;
            }
            Err(e) => {
                eprintln!("mail: the list's repair waits: {e}");
                return false;
            }
        }
    }
    if held != Some(now) {
        if let Err(e) = std::fs::write(marker, now.to_string()) {
            eprintln!("mail: the list's repair not noted: {e}");
        }
    }
    wrote
}

pub(crate) struct Repair {
    pub restored: usize,
    /// every stored message is in the list now
    pub complete: bool,
}

/// Entries for stored messages no list holds (an earlier release lost them
/// when two devices' lists met): as an older version of the list had them,
/// else from the message. All of them as read: old mail is not new mail.
/// Deleted messages are not stored, so they stay deleted. Devices doing
/// this at once make the same entries, which merge into one
pub(crate) fn repair(c: &mut Client, me: &str) -> Result<Repair, String> {
    let (mut index, from) = read_index(c)?;
    let listed: BTreeSet<&str> = index.entries.iter().map(|e| e.id.as_str()).collect();
    // stored messages not listed, by id: (hash, path)
    let mut lost: BTreeMap<String, (String, String)> = BTreeMap::new();
    for f in c.list() {
        let Some((id, hash)) = f.path.strip_prefix("mail/").and_then(|n| n.strip_suffix(".eml")).and_then(|n| n.split_once('.')) else {
            continue;
        };
        if !f.conflict && !listed.contains(id) {
            lost.insert(id.to_string(), (hash.to_string(), f.path.clone()));
        }
    }
    if lost.is_empty() {
        return Ok(Repair { restored: 0, complete: from.unread == 0 });
    }
    let mut found: Vec<Entry> = Vec::new();
    let mut older = c.versions_of(INDEX);
    older.retain(|v| !v.deleted);
    older.sort_by_key(|v| std::cmp::Reverse((v.time, v.id)));
    for v in older.iter().take(HISTORY) {
        if lost.is_empty() {
            break;
        }
        let Some(then) = c.read_version(v).ok().and_then(|b| Index::decode(&b)) else { continue };
        for e in then.entries {
            if lost.get(&e.id).is_some_and(|(hash, _)| *hash == e.hash) {
                lost.remove(&e.id);
                found.push(e);
            }
        }
    }
    let filter = filter_of(c).unwrap_or_default();
    let mut complete = from.unread == 0;
    for (id, (hash, path)) in lost {
        let raw = match c.get(&path) {
            Ok(raw) if blake3::hash(&raw).to_hex().as_str() == hash => raw,
            // changed since it was taken in: never shown as that message
            Ok(_) => continue,
            Err(_) => {
                complete = false;
                continue;
            }
        };
        // when it was stored, the same on every device
        let received = c.versions_of(&path).iter().map(|v| v.time).min().unwrap_or_default();
        found.push(rebuilt(id, hash, received, &raw, me, &filter));
    }
    let restored = found.len();
    for mut e in found {
        e.read = true;
        index.add(e);
    }
    if restored > 0 {
        write_index(c, &from, &index)?;
    }
    Ok(Repair { restored, complete })
}

// An entry from the message alone: nothing vouches for its sender any more,
// so it shows as unverified
fn rebuilt(id: String, hash: String, received: u64, raw: &[u8], me: &str, filter: &spam::Filter) -> Entry {
    let h = message::headers(raw);
    let sent = h.from_address == me && h.to != me;
    let mut e = Entry {
        id,
        received,
        from: h.from,
        from_address: h.from_address,
        to: h.to.split('@').next().unwrap_or_default().to_string(),
        subject: h.subject,
        date: h.date,
        size: raw.len() as u64,
        checks: Checks::default(),
        member: false,
        unverified: true,
        read: true,
        spam: None,
        labels: vec![],
        hash,
        sent,
        attachments: message::count_attachments(raw),
    };
    if !sent && filter.is_spam(&spam_text(&e, raw)) {
        e.spam = Some(true);
        e.labels.push("filtered".into());
    }
    e
}

#[cfg(test)]
mod tests;
