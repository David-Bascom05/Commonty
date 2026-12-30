//! The first words of each message, shown under its subject in the list
//! (docs/design/email.md, Reading). In a file of their own beside the list,
//! sealed and synced as it is: an older app, which writes the list without
//! what it does not know, leaves this file alone. Lost, it is made again
//! from the messages. No message is ever fetched from a box for its words.
use crate::lists::{self, List};
use crate::mail::{message_file, INDEX};
use crate::texts;
use commonty_app_core::message::{self, FILES};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_mail::index::Entry;
use commonty_storage::client::Client;
use commonty_storage::merged::{self, Mergeable, Merged};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;
use std::time::Duration;

pub const WORDS: &str = commonty_app_device::reads::MAIL_WORDS;

/// characters kept of a message
const MOST: usize = 100;
/// messages read between two saves: few first, what the screen shows
const FIRST: usize = 200;
const NEXT: usize = 5000;
/// and held in memory at once for their texts
const TEXTS: usize = 200;

/// By message id; a message with none (a picture alone) has empty ones, so
/// that it is not read for them again
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Words {
    pub(crate) words: BTreeMap<String, String>,
}

impl Mergeable for Words {
    fn decode(b: &[u8]) -> Option<Words> {
        serde_json::from_slice(b).ok()
    }
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
    // those of both; what one side let go, its message deleted, stays gone
    fn merge(base: Option<&Words>, a: &Words, b: &Words) -> Words {
        let had = |id: &String| base.is_some_and(|x| x.words.contains_key(id));
        let mut words = BTreeMap::new();
        for id in a.words.keys().chain(b.words.keys()) {
            let one = match (a.words.get(id), b.words.get(id)) {
                (Some(x), Some(y)) => x.max(y),
                (Some(x), None) | (None, Some(x)) if !had(id) => x,
                _ => continue,
            };
            words.insert(id.clone(), one.clone());
        }
        Words { words }
    }
}

/// The first words of a message's text, without those it quotes and without
/// characters nobody sees, which mailings pad their beginning with
pub(crate) fn of_text(text: &str) -> String {
    let unseen = |c: &char| {
        !matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
            && (!c.is_control() || c.is_whitespace())
    };
    // (not what its files are called)
    let text = text.split(FILES).next().unwrap_or_default();
    let (mut out, mut n) = (String::new(), 0);
    for word in text.lines().filter(|l| !l.starts_with('>')).flat_map(str::split_whitespace) {
        let word: String = word.chars().filter(unseen).collect();
        if word.is_empty() {
            continue;
        }
        if n > 0 {
            out.push(' ');
            n += 1;
        }
        for c in word.chars() {
            if n >= MOST {
                return out.trim_end().to_string();
            }
            out.push(c);
            n += 1;
        }
    }
    out
}

/// What a screen shows of them, never waiting on a box: a version of the file
/// that is not on this device is read behind the window, and until then the
/// last one is shown. None while there is none to go by
pub(crate) fn here(d: &Device) -> Option<Arc<Words>> {
    let s = d.this_sitting()?;
    let at = d.with_client(|c| Ok(heads(c))).ok()?;
    let of_it = |c: &Client| Ok(at.is_empty() || c.heads_of(WORDS).len() < 2 && c.is_here(WORDS));
    let last = s.memory(|r: &mut Last| r.0.clone())?;
    if last.as_ref().is_some_and(|l| l.0 == at) || d.with_client(of_it).ok()? {
        return read(&s);
    }
    s.memory(|l: &mut Looking| l.behind = true);
    look(d, &s);
    last.map(|l| l.1)
}

/// The words last read in this sitting, and the versions they are of
#[derive(Default)]
struct Last(Option<(String, Arc<Words>)>);

impl OfSitting for Last {
    const APP: &'static str = "mail";
}

fn heads(c: &Client) -> String {
    c.heads_of(WORDS).iter().map(|v| format!("{}.{} ", v.id.device, v.id.seq)).collect()
}

fn read(s: &Sitting) -> Option<Arc<Words>> {
    let at = s.device().with_client(|c| Ok(heads(c))).ok()?;
    match crate::drafts::saves(s.device()).record::<Words>(WORDS) {
        Ok(words) => {
            let words = words.unwrap_or_default();
            s.memory(|r: &mut Last| r.0 = Some((at, words.clone())));
            Some(words)
        }
        Err(e) => {
            eprintln!("mail: the list's first words cannot be read: {e}");
            None
        }
    }
}

/// The first words of texts, by id
pub(crate) fn in_short<'a>(texts: impl Iterator<Item = (&'a String, &'a String)>) -> BTreeMap<String, String> {
    texts.map(|(id, text)| (id.clone(), of_text(text))).collect()
}

/// Those of mail taken in, with the client that took it. Not kept, they are
/// found again from the messages
pub(crate) fn add(c: &mut Client, new: BTreeMap<String, String>) {
    let done = merged::read(c, WORDS).and_then(|from: Merged<Words>| {
        let mut all = from.value.clone().unwrap_or_default();
        all.words.extend(new);
        merged::write(c, WORDS, &from, &all)
    });
    if let Err(e) = done {
        eprintln!("mail: the first words of new mail not kept: {e}");
    }
}

/// What this sitting looks for behind the window
#[derive(Default)]
struct Looking {
    going: bool,
    // the whole list was gone through
    through: bool,
    // of messages opened
    found: BTreeMap<String, String>,
    // messages shown without theirs, and those deleted
    missing: Vec<Entry>,
    deleted: BTreeSet<String>,
    // could not be read: not again in this sitting
    not: HashSet<String>,
    // the file has a version that is not on this device yet
    behind: bool,
    // rows on the screen gain words: the page draws its list again. Not for
    // what a search read, which would make it search again
    tell: bool,
}

impl Looking {
    fn due(&self) -> bool {
        !self.through || self.behind || !self.found.is_empty() || !self.missing.is_empty() || !self.deleted.is_empty()
    }
}

impl OfSitting for Looking {
    const APP: &'static str = "mail";
}

/// What a look at the list met: `missing`, messages on this device whose
/// words are not known, `deleted`, those that are gone, and `found`, the words
/// of messages it read for something else. The first look of a sitting has
/// the whole list gone through
pub(crate) fn met(d: &Device, missing: Vec<Entry>, deleted: Vec<String>, found: BTreeMap<String, String>) {
    let Some(s) = d.this_sitting() else { return };
    let due = s.memory(|l: &mut Looking| {
        l.tell |= !missing.is_empty();
        l.missing.extend(missing.into_iter().filter(|e| !l.not.contains(&e.id)));
        l.deleted.extend(deleted);
        l.found.extend(found);
        l.due()
    });
    if due == Some(true) {
        look(d, &s);
    }
}

/// Messages read, for whatever reason: their texts, by id
pub(crate) fn seen(d: &Device, read: BTreeMap<String, String>) {
    texts::add(d, &read);
    begun(d, in_short(read.iter()));
}

/// The first words of messages, by id
pub(crate) fn begun(d: &Device, mut found: BTreeMap<String, String>) {
    let Some(known) = here(d) else { return };
    found.retain(|id, _| !known.words.contains_key(id));
    if let (false, Some(s)) = (found.is_empty(), d.this_sitting()) {
        s.memory(|l: &mut Looking| {
            l.found.extend(found);
            l.tell = true;
        });
        look(d, &s);
    }
}

fn look(d: &Device, s: &Sitting) {
    if s.memory(|l: &mut Looking| !std::mem::replace(&mut l.going, true)) != Some(true) {
        return;
    }
    let begun = d.behind("mail", |s| {
        std::thread::sleep(REST);
        // what comes while it saves is for the next turn
        while let Some((through, found, missing, deleted)) = s.memory(|l: &mut Looking| {
            l.going = l.due();
            l.behind = false;
            l.going.then(|| (std::mem::replace(&mut l.through, true), std::mem::take(&mut l.found), std::mem::take(&mut l.missing), std::mem::take(&mut l.deleted)))
        }).flatten() {
            let tell = s.memory(|l: &mut Looking| std::mem::take(&mut l.tell)) == Some(true);
            if let Err(e) = turn(s, !through, tell, found, missing, deleted) {
                eprintln!("mail: the list's first words wait: {e}");
                s.memory(|l: &mut Looking| (l.going, l.through) = (false, through));
                return;
            }
        }
    });
    if !begun {
        s.memory(|l: &mut Looking| l.going = false);
    }
}
const REST: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 2 });

fn turn(s: &Sitting, all: bool, tell: bool, found: BTreeMap<String, String>, mut missing: Vec<Entry>, mut deleted: BTreeSet<String>) -> Result<(), String> {
    let d = s.device();
    let last = s.memory(|r: &mut Last| r.0.as_ref().map(|l| l.0.clone())).flatten();
    let words = read(s).ok_or("not readable here yet")?;
    let now = s.memory(|r: &mut Last| r.0.as_ref().map(|l| l.0.clone())).flatten();
    if last != now {
        d.tell_page("mail");
    }
    if all {
        let list = crate::drafts::saves(d).record::<List>(INDEX)?.unwrap_or_default();
        let no_text = texts::unknown(d, list.0.entries.iter().map(|e| e.id.as_str()));
        d.with_client(|c| {
            for e in &list.0.entries {
                let known = words.words.contains_key(&e.id);
                if known && lists::gone(c, e) {
                    deleted.insert(e.id.clone());
                } else if (!known || no_text.contains(e.id.as_str())) && c.is_here(&message_file(e)) {
                    missing.push(e.clone());
                }
            }
            Ok(())
        })?;
    }
    texts::tidy(d, &deleted);
    let shown = tell && !found.is_empty();
    save(d, found, &deleted)?;
    if shown {
        d.tell_page("mail");
    }
    let mut rest = missing.as_slice();
    let mut most = FIRST;
    while !rest.is_empty() {
        let (now, later) = rest.split_at(rest.len().min(most));
        let (mut found, mut not) = (BTreeMap::new(), Vec::new());
        for some in now.chunks(TEXTS) {
            let mut read = BTreeMap::new();
            d.with_client(|c| {
                for e in some {
                    match text_here(c, e) {
                        Some(text) => drop(read.insert(e.id.clone(), text)),
                        None => not.push(e.id.clone()),
                    }
                }
                Ok(())
            })?;
            texts::add(d, &read);
            found.extend(in_short(read.iter().filter(|(id, _)| !words.words.contains_key(*id))));
        }
        s.memory(|l: &mut Looking| l.not.extend(not)).ok_or("locked")?;
        let some = !found.is_empty();
        save(d, found, &BTreeSet::new())?;
        // the newest, which the screen shows, and once all are there
        if some && (most == FIRST || later.is_empty()) {
            d.tell_page("mail");
        }
        (rest, most) = (later, NEXT);
    }
    Ok(())
}

// from the message as it was taken in, if all of it is on this device
fn text_here(c: &Client, e: &Entry) -> Option<String> {
    let file = message_file(e);
    let raw = c.is_here(&file).then(|| c.get(&file).ok()).flatten()?;
    (blake3::hash(&raw).to_hex().as_str() == e.hash).then(|| message::searched(&raw))
}

fn save(d: &Device, found: BTreeMap<String, String>, deleted: &BTreeSet<String>) -> Result<(), String> {
    if found.is_empty() && deleted.is_empty() {
        return Ok(());
    }
    crate::drafts::saves(d).update(WORDS, |now: Option<&Words>| {
        let mut all = now.cloned().unwrap_or_default();
        all.words.extend(found);
        all.words.retain(|id, _| !deleted.contains(id));
        Ok((Some(&all) != now).then_some(all))
    })
    .map(drop)
}

#[cfg(test)]
mod tests;
