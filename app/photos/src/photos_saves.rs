//! Albums' files are saved through core's saves (commonty-app-device,
//! saves.rs): on this device when the call returns, with a sync under way or
//! no box in reach, and sent by the device later.
use commonty_app_device::device::Device;
use commonty_app_device::saves::{NotSaved, Stamp, Saves, Text, MOST_BYTES};
use commonty_photos_store::{joined, library};
use commonty_storage::merged::Join;

/// Whether a file of Photos is one of an album's.
pub(crate) fn is_album(name: &str) -> bool {
    name.starts_with(library::ALBUMS) || name.starts_with(library::DETAILS)
}

fn join_of(name: &str) -> Join {
    if name.starts_with(library::DETAILS) { joined::details } else { joined::album }
}

// the newest text, with any typed beside it on another device joined in
fn read(s: &Saves, name: &str) -> Result<Option<(Vec<u8>, Text)>, String> {
    let Some(t) = s.read(name)? else { return Ok(None) };
    let mut all = t.bytes.clone();
    for o in &t.others {
        all = join_of(name)(None, &all, &s.read_other(name, o.stamp)?).ok_or_else(|| format!("{name} does not read, so it is left as it is"))?;
    }
    Ok(Some((all, t)))
}

pub(crate) fn get(d: &Device, name: &str) -> Result<Vec<u8>, String> {
    read(&d.saves("photos"), name)?.map(|r| r.0).ok_or_else(|| format!("{name} is not there"))
}

// Saved on the text `on`; the ones that were joined into it let go
fn save(s: &Saves, name: &str, bytes: &[u8], on: Option<&Text>) -> Result<bool, String> {
    match s.save_now(name, bytes, on.map(|t| t.stamp)) {
        Ok(_) => {
            for o in on.map(|t| t.others.as_slice()).unwrap_or_default() {
                s.remove(name, o.stamp).map_err(|e| e.to_string())?;
            }
            Ok(true)
        }
        Err(NotSaved::Changed) => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

/// Read, changed and saved; made again from the newer text if one was saved
/// meanwhile.
pub(crate) fn update(d: &Device, name: &str, change: &mut commonty_storage::merged::Change) -> Result<Option<Vec<u8>>, String> {
    let s = d.saves("photos");
    for _ in 0..8 {
        let now = read(&s, name)?;
        let Some(new) = change(now.as_ref().map(|r| r.0.as_slice()))? else { return Ok(now.map(|r| r.0)) };
        if save(&s, name, &new, now.as_ref().map(|r| &r.1))? { return Ok(Some(new)); }
    }
    Err(format!("{name} keeps changing; try again"))
}

pub(crate) fn put(d: &Device, name: &str, bytes: &[u8]) -> Result<(), String> {
    update(d, name, &mut |_| Ok(Some(bytes.to_vec()))).map(|_| ())
}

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
        if !listed.iter().any(|(n, _)| *n == name) { listed.push((name, format!("saved {}", w.at))); }
    }
    let mut out = Vec::new();
    for (name, stamp) in listed {
        // one that cannot be read now stays listed: the reader says so
        if !matches!(s.read(&name), Ok(None)) { out.push((name, stamp)); }
    }
    Ok(out)
}
