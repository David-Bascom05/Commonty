//! Albums' files are saved through core's saves (commonty-app-device,
//! saves.rs): on this device when the call returns, with a sync under way or
//! no box in reach, and sent by the device later.
use commonty_app_device::device::Device;
use commonty_app_device::saves::{NotSaved, Stamp, Saves, MOST_BYTES};
use commonty_photos_store::{joined, library};
use commonty_storage::merged::Join;

/// Whether a file of Photos is one of an album's.
pub(crate) fn is_album(name: &str) -> bool {
    name.starts_with(library::ALBUMS) || name.starts_with(library::DETAILS)
}

fn join_of(name: &str) -> Join {
    if name.starts_with(library::DETAILS) { joined::details } else { joined::album }
}

/// What `update` left: the file as it now is, or nothing saved.
pub(crate) enum Saved { As(Option<Vec<u8>>), TooLarge }

// Every text of a name joined, and the stamps of those that were
struct Now { all: Vec<u8>, joined: Vec<Stamp> }

fn read(s: &Saves, name: &str) -> Result<Option<Now>, String> {
    let Some(t) = s.read(name)? else { return Ok(None) };
    let mut stamps = std::iter::once(t.stamp).chain(t.others.iter().map(|o| o.stamp));
    // the text typed here and still waiting, joined with another device's on
    // what it was typed on: else its changes and theirs look alike
    let unsent = stamps.find(Stamp::waits);
    let base = unsent.map(|u| s.typed_on(name, u)).unwrap_or(Ok(None));
    let (mut all, first) = match unsent {
        Some(u) if u != t.stamp => (s.read_other(name, u)?, u),
        _ => (t.bytes.clone(), t.stamp),
    };
    let mut joined = vec![first];
    let base = match base {
        Ok(base) => base,
        // without it, nothing is joined: the text here stands, theirs beside
        Err(e) => {
            eprintln!("photos: {name} not joined yet: {e}");
            return Ok(Some(Now { all, joined }));
        }
    };
    for stamp in std::iter::once(t.stamp).chain(t.others.iter().map(|o| o.stamp)).filter(|o| *o != first) {
        // one that cannot be read now stays beside, for a later change
        let other = if stamp == t.stamp { Ok(t.bytes.clone()) } else { s.read_other(name, stamp) };
        match other {
            Ok(other) => {
                all = join_of(name)(base.as_deref(), &all, &other).ok_or_else(|| format!("{name} does not read, so it is left as it is"))?;
                joined.push(stamp);
            }
            Err(e) => eprintln!("photos: {name} not joined yet: {e}"),
        }
    }
    Ok(Some(Now { all, joined }))
}

pub(crate) fn get(d: &Device, name: &str) -> Result<Vec<u8>, String> {
    read(&d.saves("photos"), name)?.map(|r| r.all).ok_or_else(|| format!("{name} is not there"))
}

// one change at a time: two of this device's never save over each other
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Read, changed and saved; made again from the newer text if one was saved
/// meanwhile, until it is. `TooLarge`: more than a save holds, nothing saved.
pub(crate) fn update(d: &Device, name: &str, change: &mut commonty_storage::merged::Change) -> Result<Saved, String> {
    let s = d.saves("photos");
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let now = read(&s, name)?;
        let Some(new) = change(now.as_ref().map(|r| r.all.as_slice()))? else { return Ok(Saved::As(now.map(|r| r.all))) };
        if !fits(new.len()) { return Ok(Saved::TooLarge); }
        let Some(joined) = now.map(|r| r.joined) else {
            match s.save_now(name, &new, None) {
                Ok(_) => return Ok(Saved::As(Some(new))),
                Err(NotSaved::Changed) => continue,
                Err(e) => return Err(e.to_string()),
            }
        };
        // saved on this device's own text while one waits to be sent (a
        // newer one from another device may be listed before it), else on
        // the newest: only that one is taken
        for on in &joined {
            match s.save_now(name, &new, Some(*on)) {
                Ok(_) => {
                    for other in joined.iter().filter(|o| *o != on) {
                        s.remove(name, *other).map_err(|e| e.to_string())?;
                    }
                    return Ok(Saved::As(Some(new)));
                }
                Err(NotSaved::Changed) => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        // saved meanwhile: read and changed again
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

pub(crate) fn put(d: &Device, name: &str, bytes: &[u8]) -> Result<(), String> {
    update(d, name, &mut |_| Ok(Some(bytes.to_vec()))).map(|_| ())
}

/// What waits for `name` goes into storage, before it is written there itself.
pub(crate) fn give(d: &Device) -> Result<(), String> { d.saves("photos").give_now() }

pub(crate) fn delete(d: &Device, name: &str) -> Result<(), String> {
    let s = d.saves("photos");
    let Some(t) = s.read(name)? else { return Ok(()) };
    for stamp in std::iter::once(t.stamp).chain(t.others.iter().map(|o| o.stamp)).collect::<Vec<Stamp>>() {
        s.remove(name, stamp).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Too large for a save (an album of some fifteen thousand photos): written
/// as any other file is.
pub(crate) fn fits(bytes: usize) -> bool { bytes <= MOST_BYTES }

/// The names under `prefix`: what storage lists (`listed`) and what is saved
/// here and not there yet, without any removed here.
pub(crate) fn list(d: &Device, prefix: &str, mut listed: Vec<(String, String)>) -> Result<Vec<(String, String)>, String> {
    let s = d.saves("photos");
    for w in s.waiting() {
        let Some(name) = w.name.filter(|n| n.starts_with(prefix)) else { continue };
        // a stamp of its own while it waits, with storage's: another device's
        // change can arrive meanwhile, and is read then
        let stamp = format!("saved {}", w.at);
        match listed.iter_mut().find(|(n, _)| *n == name) {
            Some(there) => there.1 = format!("{stamp} on {}", there.1),
            None => listed.push((name, stamp)),
        }
    }
    let mut out = Vec::new();
    for (name, stamp) in listed {
        // one that cannot be read now stays listed: the reader says so
        if !matches!(s.read(&name), Ok(None)) { out.push((name, stamp)); }
    }
    Ok(out)
}
