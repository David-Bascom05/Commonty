//! Pictures among the person's files, found by what they show
//! (docs/design/photos-search.md, Files): looked at behind the window after the
//! texts (search.rs), the newest first, and kept on this device alone.
use crate::search::{rest, FETCHES};
use crate::APP;
use commonty_app_device::files::{shown, Shown};
use commonty_app_device::shelf::{self, Kept, Shelved};
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_app_looks::{self as looks, kept};
use commonty_storage::client::Client;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

/// a larger one is found by its name alone
const LARGEST: u64 = 32 << 20;
/// pictures in a row that no box gave: the rest waits for the next sync
const AWAY: usize = 3;
/// looked at and not kept yet, and for how long
const TOGETHER: usize = 256;
const HELD: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 5 });

pub(crate) struct Pictures;
impl Shelved for Pictures {
    const APP: &'static str = APP;
    const FOLDER: &'static str = "files-pictures";
    const SEALED: &'static str = "commonty files pictures 1";
}

fn is_picture(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| ["jpg", "jpeg", "png", "webp", "gif"].iter().any(|k| e.eq_ignore_ascii_case(k)))
}

type Of = HashMap<Arc<str>, Vec<Shown>>;
/// The pictures there are, by what is in them, and the copy of storage they were listed from
#[derive(Default)]
struct List(Option<(Weak<Client>, Arc<Of>)>);
impl OfSitting for List {
    const APP: &'static str = APP;
}

fn listed(s: &Sitting) -> Result<Arc<Of>, String> {
    let c = s.device().read_copy()?;
    if let Some(l) = s.memory(|l: &mut List| l.0.as_ref().filter(|(of, _)| of.as_ptr() == Arc::as_ptr(&c)).map(|(_, l)| l.clone())).ok_or("locked")? {
        return Ok(l);
    }
    let mut all = Of::new();
    for f in shown(&c).into_iter().filter(|f| is_picture(&f.name)) {
        all.entry(kept::id_of(&hex::encode(f.content))).or_default().push(f);
    }
    let all = Arc::new(all);
    s.memory(|l: &mut List| l.0 = Some((Arc::downgrade(&c), all.clone()))).ok_or("locked")?;
    Ok(all)
}

/// Those not looked at yet, one after the other, until `again` says that the files changed
pub(crate) fn pass(s: &Sitting, again: &dyn Fn() -> bool) -> Result<(), String> {
    let d = s.device();
    let list = listed(s)?;
    kept::tidy::<Pictures>(d, &|id| !list.contains_key(id));
    if !looks::here(d) {
        return Ok(());
    }
    let Some(shelf) = shelf::of::<Pictures>(d) else { return Err("no place for what the pictures show".into()) };
    let mut due: Vec<(&Arc<str>, &Shown)> = list.iter().filter(|(id, _)| !shelf.has(id)).filter_map(|(id, all)| all.iter().max_by_key(|f| f.time).map(|f| (id, f))).filter(|(_, f)| f.size <= LARGEST).collect();
    if due.is_empty() {
        return Ok(());
    }
    due.sort_by_key(|(_, f)| std::cmp::Reverse(f.time));
    let Some(eyes) = looks::eyes(s)? else { return Ok(()) };
    let mut held = Vec::new();
    let done = look(s, &eyes, due, again, &mut held);
    shelf::add::<Pictures>(d, held);
    done
}

fn look(s: &Sitting, eyes: &looks::Eyes, due: Vec<(&Arc<str>, &Shown)>, again: &dyn Fn() -> bool, held: &mut Vec<Kept>) -> Result<(), String> {
    let (mut away, mut since) = (0, Instant::now());
    for (id, f) in due {
        if again() || !s.now() {
            break;
        }
        let began = Instant::now();
        match bytes_of(s, f) {
            Ok(Some(b)) => {
                away = 0;
                held.push(kept::look(eyes, id.clone(), &b)?);
            }
            // not on this phone
            Ok(None) => continue,
            Err(e) => {
                away += 1;
                if away == AWAY {
                    return Err(e);
                }
            }
        }
        if held.len() >= TOGETHER || since.elapsed() >= HELD {
            shelf::add::<Pictures>(s.device(), std::mem::take(held));
            since = Instant::now();
        }
        let Some(long) = kept::rests(began.elapsed()) else { return Err("the battery is low".into()) };
        rest(s, if cfg!(test) { Duration::ZERO } else { long.min(Duration::from_secs(30)) });
    }
    Ok(())
}

fn bytes_of(s: &Sitting, f: &Shown) -> Result<Option<Vec<u8>>, String> {
    let d = s.device();
    let c = d.read_copy()?;
    if !FETCHES && !c.is_here(&f.stored) {
        return Ok(None);
    }
    commonty_app_device::net::after_people();
    let b = commonty_app_device::plans::read(d, &f.stored, 0, f.size)?;
    // another version came while it was read: the next pass has it
    if b.len() as u64 != f.size || c.resolve(&f.stored).map(|v| v.content).ok() != Some(f.content) {
        return Err("it changed".into());
    }
    Ok(Some(b))
}

/// The files that look like these words, the nearest first, without those `found` already
pub(crate) fn like(s: &Sitting, words: &str, found: &HashSet<&str>) -> Vec<Shown> {
    let near = kept::like::<Pictures>(s, words);
    if near.is_empty() {
        return Vec::new();
    }
    let Ok(list) = listed(s) else { return Vec::new() };
    near.iter().flat_map(|id| list.get(id).into_iter().flatten()).filter(|f| !found.contains(f.name.as_str())).cloned().collect()
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
