//! The files Mail's devices all write (the list, the spam filter, the first
//! words), read and changed whole: what another device wrote meanwhile is
//! joined in as each joins (`Mergeable`), and one that cannot be read is an
//! error and left as it is. All of it through core's saves
//! (commonty_app_device::saves): kept on this device at once, a sync under
//! way or no box in reach
use crate::drafts::saves;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_storage::client::Client;
use commonty_storage::merged::{self, Mergeable};
use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;

// each as it was last read or changed in this sitting, for a screen that
// waits on no box
#[derive(Default)]
struct Records(HashMap<String, Arc<dyn Any + Send + Sync>>);

impl OfSitting for Records {
    const APP: &'static str = "mail";
}

/// The versions of `name` there are now: what was read of these is still so
pub(crate) fn heads(c: &Client, name: &str) -> String {
    c.heads_of(name).iter().map(|v| format!("{}.{} ", v.id.device, v.id.seq)).collect()
}

/// The record as it is, what waits here in it; None when it was never saved
pub(crate) fn record<T: Mergeable + Send + Sync + 'static>(d: &Device, name: &str) -> Result<Option<Arc<T>>, String> {
    let now = saves(d).record::<T>(name)?;
    known(d, name, &now);
    Ok(now)
}

fn known<T: Send + Sync + 'static>(d: &Device, name: &str, now: &Option<Arc<T>>) {
    if let (Some(s), Some(now)) = (d.this_sitting(), now) {
        s.memory(|r: &mut Records| r.0.insert(name.into(), now.clone()));
    }
}

/// The record for a screen, which waits on no box for it: one that is not on
/// this device yet is as it was last known, and comes behind it (`settled`)
pub(crate) fn here<T: Mergeable + Default + Send + Sync + 'static>(d: &Device, name: &str) -> Arc<T> {
    if d.with_client(|c| Ok(merged::here(c, name))) == Ok(true) {
        match record(d, name) {
            Ok(r) => return r.unwrap_or_default(),
            Err(e) => eprintln!("mail: {name} cannot be read: {e}"),
        }
    }
    last(d, name)
}

fn last<T: Default + Send + Sync + 'static>(d: &Device, name: &str) -> Arc<T> {
    let known = d.this_sitting().and_then(|s| s.memory(|r: &mut Records| r.0.get(name).cloned())).flatten();
    known.and_then(|k| k.downcast().ok()).unwrap_or_default()
}

/// The record fetched, and whether it is other than a screen was shown
pub(crate) fn settled<T: Mergeable + Default + PartialEq + Send + Sync + 'static>(d: &Device, name: &str) -> bool {
    let was = last::<T>(d, name);
    match record::<T>(d, name) {
        Ok(now) => now.unwrap_or_default() != was,
        Err(e) => {
            eprintln!("mail: {name} is looked at later: {e}");
            false
        }
    }
}

/// What a person is told when a change needs what is not readable here yet
pub(crate) const UNREAD: &str = "This cannot be changed now: it is not on this device yet.";

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs())
}

/// The record changed: `change` makes the new one from it, None to leave it.
/// On this device when it returns. One whose text is on a box out of reach is
/// changed beside it, and the two are joined once both are read: what a person
/// does is never refused for want of a box
pub(crate) fn update<T: Mergeable + Send + Sync + 'static>(d: &Device, name: &str, change: impl FnOnce(Option<&T>) -> Result<Option<T>, String>) -> Result<(), String> {
    update_seen(d, name, |now, _| change(now))
}

/// The same, and `change` is told whether the record was read. Where it was
/// not, that something is not in it says nothing: a change that takes
/// something away is written with its time, or refused with `UNREAD`
pub(crate) fn update_seen<T: Mergeable + Send + Sync + 'static>(d: &Device, name: &str, change: impl FnOnce(Option<&T>, bool) -> Result<Option<T>, String>) -> Result<(), String> {
    let (s, mut change) = (saves(d), Some(change));
    let mut made = |now: Option<&T>, read| change.take().ok_or("it is read once")?(now, read);
    let mut asked = false;
    let done = s.update(name, |now| {
        asked = true;
        made(now, true)
    });
    if asked || done.is_ok() {
        return done.map(|now| known(d, name, &now));
    }
    eprintln!("mail: {name} is not read here, and is changed beside it: {}", done.err().unwrap_or_default());
    let mut new = None;
    s.update_here(name, joined::<T>, &mut |now| {
        let now = now.map(|b| T::decode(b).ok_or_else(|| format!("{name} is not one this version reads"))).transpose()?;
        new = made(now.as_ref(), false)?;
        Ok(new.as_ref().map(T::encode))
    })?;
    // the screen has it at once, with what was last known
    if let Some(new) = new {
        let known = d.this_sitting().and_then(|s| s.memory(|r: &mut Records| r.0.get(name).cloned())).flatten();
        let both = known.and_then(|k| k.downcast::<T>().ok()).map(|k| T::merge(None, &k, &new));
        self::known(d, name, &Some(Arc::new(both.unwrap_or(new))));
    }
    Ok(())
}

fn joined<T: Mergeable>(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    Some(T::merge(base.and_then(T::decode).as_ref(), &T::decode(a)?, &T::decode(b)?).encode())
}
