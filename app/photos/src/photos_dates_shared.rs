//! A corrected date in the albums shared with others
//! (docs/design/photos-dates.md): an album's entry says when its photo was
//! taken as this account's library says it now. Asked each time an album is
//! read, so one not reached at the correction is mended at the next reading.
use crate::photos_albums::{grant_again, parse, PhotosAlbumsExt};
use commonty_accounts_worker::content::Namespace;
use commonty_app_device::device::Device;
use commonty_photos_core::library::Library;
use commonty_photos_store::album::{self, Shared};
use serde_json::Value;

type Key = [u8; 32];

// whether one of this account's entries says another date than its library
fn old(lib: &Library, me: &Key, entries: &[Shared]) -> bool {
    entries.iter().filter(|e| e.by == *me).any(|e| lib.get(&e.id).is_some_and(|i| album::when(i) != (e.taken, e.offset_minutes, e.sure)))
}

/// An album was read, `entries` of it: what of ours it says of an old date is written anew.
pub(crate) fn heard(d: &Device, ns: &Namespace, me: &Key, entries: &[Shared]) {
    let differs = |d: &Device, mine: &[Shared]| crate::photos::library_of(d).is_ok_and(|p| old(p.read().library(), me, mine));
    if !differs(d, entries) { return; }
    let (ns, me, mine) = (ns.clone(), *me, entries.iter().filter(|e| e.by == *me).cloned().collect::<Vec<_>>());
    d.behind("photos", move |s| {
        let d = s.device();
        // the newer word may be another of our devices': the library is read first,
        // so that two devices do not write their own over and over
        crate::photos::read_again(d);
        if !crate::photos::library_of(d).is_ok_and(|p| old(p.read().library(), &me, &mine)) { return; }
        if let Err(e) = grant_again(d, &ns) { eprintln!("photos: a corrected date not yet in a shared album: {e}"); }
    });
}

/// Dates were corrected: the albums that have these photos are read again, and so mended.
pub(crate) fn corrected(d: &Device, ids: &[Key]) {
    let cards = d.shared_cache_get("albums").unwrap_or(Value::Null);
    let ids: Vec<String> = ids.iter().map(hex::encode).collect();
    let has = |album: &str| d.shared_cache_get(&format!("a/{album}")).is_some_and(|v| v["entries"].as_array().into_iter().flatten().any(|e| e["by"] == "You" && ids.iter().any(|i| e["id"] == i.as_str())));
    let of: Vec<Namespace> = cards.as_array().into_iter().flatten().filter_map(|c| c["album"].as_str()).filter(|a| has(a)).filter_map(|a| parse(a).ok()).collect();
    if of.is_empty() { return; }
    d.behind("photos", move |s| for ns in &of {
        if let Err(e) = s.device().shared_album_changed(ns) { eprintln!("photos: a corrected date not yet in a shared album: {e}"); }
    });
}
