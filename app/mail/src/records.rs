//! The files Mail's devices all write (the list, the spam filter, the first
//! words), read and changed whole: what another device wrote meanwhile is
//! joined in as each joins (`Mergeable`), and one that cannot be read is an
//! error and left as it is. Read once a sitting, and again only when it is
//! another
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_storage::client::Client;
use commonty_storage::merged::{self, Mergeable, Merged};
use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Default)]
struct Records(HashMap<String, (String, Arc<dyn Any + Send + Sync>)>);

impl OfSitting for Records {
    const APP: &'static str = "mail";
}

/// The versions of `name` there are now: what was read of these is still so
pub(crate) fn heads(c: &Client, name: &str) -> String {
    c.heads_of(name).iter().map(|v| format!("{}.{} ", v.id.device, v.id.seq)).collect()
}

/// The record as it is; None when it was never saved
pub(crate) fn record<T: Mergeable + Send + Sync + 'static>(d: &Device, name: &str) -> Result<Option<Arc<T>>, String> {
    let s = d.this_sitting().ok_or("locked")?;
    let known = s.memory(|r: &mut Records| r.0.get(name).cloned()).ok_or("locked")?;
    let (at, read, whole) = d.with_client(|c| {
        let at = heads(c, name);
        if let Some(value) = known.filter(|k| k.0 == at).and_then(|k| k.1.downcast::<T>().ok()) {
            return Ok((at, Some(value), false));
        }
        let r: Merged<T> = merged::read(c, name).map_err(|e| e.to_string())?;
        let whole = r.unread == 0;
        Ok((at, r.value.map(Arc::new), whole))
    })?;
    // one with a copy not readable yet is read again at the next look
    if let (true, Some(value)) = (whole, &read) {
        s.memory(|r: &mut Records| r.0.insert(name.into(), (at, value.clone())));
    }
    Ok(read)
}

/// The record for a screen, which waits on no box for it: one that is not on
/// this device yet is as it was last known, and comes behind it (`settled`)
pub(crate) fn here<T: Mergeable + Default + Send + Sync + 'static>(d: &Device, name: &str) -> Arc<T> {
    let on_device = d.with_client(|c| Ok(heads(c, name).is_empty() || (c.heads_of(name).len() < 2 && c.is_here(name))));
    if on_device == Ok(true) {
        match record(d, name) {
            Ok(r) => return r.unwrap_or_default(),
            Err(e) => eprintln!("mail: {name} cannot be read: {e}"),
        }
    }
    let known = d.this_sitting().and_then(|s| s.memory(|r: &mut Records| r.0.get(name).map(|k| k.1.clone()))).flatten();
    known.and_then(|k| k.downcast().ok()).unwrap_or_default()
}

/// The record fetched, and whether it is other than a screen was shown
pub(crate) fn settled<T: Mergeable + Default + PartialEq + Send + Sync + 'static>(d: &Device, name: &str) -> bool {
    let was = here::<T>(d, name);
    match record::<T>(d, name) {
        Ok(now) => now.unwrap_or_default() != was,
        Err(e) => {
            eprintln!("mail: {name} is looked at later: {e}");
            false
        }
    }
}

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs())
}

/// The record changed: `change` makes the new one from it, None to leave it.
/// In this device's storage when it returns
pub(crate) fn update<T: Mergeable>(d: &Device, name: &str, change: impl FnOnce(Option<&T>) -> Result<Option<T>, String>) -> Result<(), String> {
    d.by("mail").with_client_mut(|c| {
        let from: Merged<T> = merged::read(c, name).map_err(|e| e.to_string())?;
        let Some(new) = change(from.value.as_ref())? else { return Ok(()) };
        merged::write(c, name, &from, &new).map_err(|e| e.to_string())?;
        c.save().map_err(|e| e.to_string())
    })
}

/// Two records changed as one, so that no failure keeps one without the
/// other. False, and nothing done, when one of them cannot be read
pub(crate) fn update_two<A: Mergeable, B: Mergeable>(d: &Device, names: [&str; 2], change: impl FnOnce(Option<&A>, Option<&B>) -> Result<(A, B), String>) -> Result<bool, String> {
    d.by("mail").with_client_mut(|c| {
        let (Ok(a), Ok(b)) = (merged::read::<A>(c, names[0]), merged::read::<B>(c, names[1])) else { return Ok(false) };
        let (new_a, new_b) = change(a.value.as_ref(), b.value.as_ref())?;
        // copies still to fold in: only a write over one record does that
        let put = if a.conflicted() || b.conflicted() {
            merged::write(c, names[1], &b, &new_b).and_then(|_| merged::write(c, names[0], &a, &new_a)).map(drop)
        } else {
            c.put_all(&[(names[1], Some(&new_b.encode())), (names[0], Some(&new_a.encode()))]).map(drop)
        };
        put.map_err(|e| e.to_string())?;
        c.save().map_err(|e| e.to_string())?;
        Ok(true)
    })
}
