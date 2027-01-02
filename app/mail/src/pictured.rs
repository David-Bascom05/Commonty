//! Pictures sent with mail, found by what they show (docs/design/
//! photos-search.md, Mail): looked at behind the window after the first words
//! (words.rs), from the messages that are on this device, and kept on this
//! device alone. No message is fetched for its pictures. Spam and the Trash
//! are never looked at, nor found.
use crate::lists;
use crate::mail::{last_list, message_file};
use commonty_app_core::message;
use commonty_app_device::device::Device;
use commonty_app_device::find::{Ask, Hit, How};
use commonty_app_device::shelf::{self, Kept, Shelved};
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_app_looks::{self as looks, kept};
use commonty_mail::index::{Entry, Filter};
use serde_json::json;
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// looked at of one message
const MOST: usize = 20;
/// read and not kept yet, and for how long
const TOGETHER: usize = 256;
const HELD: Duration = Duration::from_secs(5);

struct Pictures;
impl Shelved for Pictures {
    const APP: &'static str = "mail";
    const FOLDER: &'static str = "mail-pictures";
    const SEALED: &'static str = "commonty mail pictures 1";
}

/// This device is no longer the account's
pub(crate) fn remove(d: &Device) {
    shelf::remove::<Pictures>(d);
}

/// Whether a search may find it: what Mail's own shows, never spam nor the Trash
fn may(d: &Device) -> impl Fn(&Entry) -> bool {
    let all = Filter { everywhere: true, folders: crate::folders::here(d).names(), ..Filter::default() };
    move |e| e.attachments > 0 && e.matches(&all)
}
// its first stands for the message: with it, all of them were looked at
fn first(e: &Entry) -> std::sync::Arc<str> {
    kept::id_of(&format!("{}:0", e.id))
}
fn message_of(id: &str) -> &str {
    id.split(':').next().unwrap_or(id)
}

#[derive(Default)]
struct Passing {
    going: bool,
    again: bool,
}
impl OfSitting for Passing {
    const APP: &'static str = "mail";
}

/// Those not looked at yet. On the thread it is called on, one at a time
pub(crate) fn look(s: &Sitting) {
    let begin = s.memory(|p: &mut Passing| {
        p.again = true;
        !std::mem::replace(&mut p.going, true)
    });
    if begin != Some(true) {
        return;
    }
    while s.memory(|p: &mut Passing| {
        p.going = std::mem::take(&mut p.again);
        p.going
    }) == Some(true) {
        if let Err(e) = pass(s) {
            if s.now() {
                eprintln!("mail: the pictures wait: {e}");
            }
        }
    }
}

fn pass(s: &Sitting) -> Result<(), String> {
    let d = s.device();
    let (list, _) = lists::here(d, &last_list(d, &d.account_key()?))?;
    let may = may(d);
    let mut all: Vec<&Entry> = list.all().into_iter().filter(|e| may(e)).collect();
    let there: HashSet<&str> = all.iter().map(|e| e.id.as_str()).collect();
    let here = looks::here(d);
    kept::tidy::<Pictures>(d, &|id| !there.contains(message_of(id)));
    // (anybody may have sent them)
    if !here || !looks::APART {
        return Ok(());
    }
    let Some(shelf) = shelf::of::<Pictures>(d) else { return Err("no place for what the pictures show".into()) };
    d.with_client(|c| {
        all.retain(|e| !shelf.has(&first(e)) && c.is_here(&message_file(e)));
        Ok(())
    })?;
    if all.is_empty() {
        return Ok(());
    }
    let Some(eyes) = looks::eyes(s)? else { return Ok(()) };
    let mut held = Vec::new();
    let done = each(s, &eyes, &all, &mut held);
    shelf::add::<Pictures>(d, held);
    done
}

fn each(s: &Sitting, eyes: &looks::Eyes, all: &[&Entry], held: &mut Vec<Kept>) -> Result<(), String> {
    let d = s.device();
    let mut since = Instant::now();
    for e in all {
        // newer ones came: those first
        if s.memory(|p: &mut Passing| p.again) != Some(false) {
            break;
        }
        let began = Instant::now();
        // (gone to the boxes meanwhile: no message is fetched for this)
        let file = message_file(e);
        let raw = d.with_client(|c| Ok(c.is_here(&file).then(|| c.get(&file).ok()).flatten()))?;
        let Some(raw) = raw.filter(|r| blake3::hash(r).to_hex().as_str() == e.hash) else { continue };
        let pictures: Vec<_> = message::attachments(&raw).into_iter().filter(|(name, _)| kept::is_picture(name)).take(MOST).collect();
        // all of a message together: a lock between two leaves none of it
        let mut of_it = Vec::new();
        for (n, (_, bytes)) in pictures.iter().enumerate() {
            of_it.push(kept::look(eyes, kept::id_of(&format!("{}:{n}", e.id)), bytes)?);
        }
        if of_it.is_empty() {
            of_it.push(kept::nothing(first(e)));
        }
        held.extend(of_it);
        if held.len() >= TOGETHER || since.elapsed() >= HELD {
            shelf::add::<Pictures>(d, std::mem::take(held));
            since = Instant::now();
        }
        let Some(long) = kept::rests(began.elapsed()) else { return Err("the battery is low".into()) };
        if !cfg!(test) {
            std::thread::sleep(long.min(Duration::from_secs(10)));
        }
    }
    Ok(())
}

/// The messages with a picture that looks like the words, the nearest first, without those `found` already
pub(crate) fn like(ask: &Ask, found: &HashSet<&str>) -> Result<Vec<Hit>, String> {
    // with one of Mail's own signs (from:ann) it is no line for a picture
    if ask.words.split_whitespace().any(|w| w.contains(':')) {
        return Ok(Vec::new());
    }
    let near = kept::like::<Pictures>(ask.sitting(), &ask.words.replace('"', " "));
    if near.is_empty() {
        return Ok(Vec::new());
    }
    let d = ask.device();
    let (list, _) = lists::here(d, &last_list(d, &d.account_key()?))?;
    let may = may(d);
    let who = |e: &Entry| if e.from.is_empty() { e.from_address.clone() } else { e.from.clone() };
    let asked = |e: &Entry| ask.chips.iter().all(|c| match (c.kind.as_str(), c.value.as_str()) {
        ("from", v) => !e.sent && (who(e) == v || e.from_address == v),
        ("with", v) => v == crate::find::FILE,
        _ => false,
    });
    let by_id: std::collections::HashMap<&str, &Entry> = list.all().into_iter().filter(|e| may(e) && asked(e)).map(|e| (e.id.as_str(), e)).collect();
    let mut once = HashSet::new();
    let mut shown: Vec<&Entry> = near.iter().map(|id| message_of(id)).filter(|id| !found.contains(id) && once.insert(*id)).filter_map(|id| by_id.get(id).copied()).collect();
    d.with_client(|c| {
        shown.retain(|e| !lists::gone(c, e));
        Ok(())
    })?;
    Ok(shown.into_iter().map(|e| Hit {
        id: e.id.clone(),
        title: if e.subject.is_empty() { "(no subject)".into() } else { e.subject.clone() },
        under: if e.sent { format!("To {}", e.to) } else { who(e) },
        at: Some(e.received as i64),
        how: How::Looks,
        line: None,
        picture: None,
        open: ("mail".into(), json!({ "open": e.id })),
    }).collect())
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
