//! Albums' files are saved through core's saves (commonty-app-device,
//! saves.rs): on this device when the call returns, with a sync under way or
//! no box in reach, and sent by the device later.
use commonty_app_device::device::Device;
use commonty_app_device::reads::READ_DEADLINE;
use commonty_app_device::saves::{NotSaved, Stamp, MOST_BYTES};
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

pub(crate) fn get(d: &Device, name: &str) -> Result<Vec<u8>, String> {
    d.saves("photos").joined(name, join_of(name), READ_DEADLINE)?.map(|r| r.bytes).ok_or_else(|| format!("{name} is not there"))
}

// a change waits this long for a text at the boxes, then goes on without it
const A_CHANGE: std::time::Duration = std::time::Duration::from_secs(1);

// one change at a time: two of this device's never save over each other
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Read, changed and saved; made again from the newer text if one was saved
/// meanwhile, until it is. `TooLarge`: more than a save holds, nothing saved.
pub(crate) fn update(d: &Device, name: &str, change: &mut commonty_storage::merged::Change) -> Result<Saved, String> {
    let s = d.saves("photos");
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let now = s.joined(name, join_of(name), A_CHANGE)?;
        let Some(new) = change(now.as_ref().map(|r| r.bytes.as_slice()))? else { return Ok(Saved::As(now.map(|r| r.bytes))) };
        if !fits(new.len()) { return Ok(Saved::TooLarge); }
        let Some(joined) = now.map(|r| r.of) else {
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
    let mut waits = std::collections::BTreeSet::new();
    for w in s.waiting() {
        let Some(name) = w.name.filter(|n| n.starts_with(prefix)) else { continue };
        if !listed.iter().any(|(n, _)| *n == name) { listed.push((name.clone(), format!("saved {}", w.at))); }
        waits.insert(name);
    }
    let mut out = Vec::new();
    for (name, stamp) in listed {
        match s.read(&name) {
            Ok(None) => {}
            // the texts it is made of, this device's and the others': one more
            // that comes while this one waits is read too, and one that could
            // not be read once it can
            Ok(Some(t)) if waits.contains(&name) || !t.others.is_empty() => {
                let of = match s.joined(&name, join_of(&name), READ_DEADLINE) { Ok(Some(j)) => j.of, _ => vec![t.stamp] };
                let all: Vec<String> = of.iter().map(|s| s.to_string()).collect();
                out.push((name, format!("saved {}", all.join(" "))));
            }
            // one that cannot be read now stays listed: the reader says so
            _ => out.push((name, stamp)),
        }
    }
    Ok(out)
}
