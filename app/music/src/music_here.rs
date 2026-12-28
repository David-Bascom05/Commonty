//! Songs kept on this device (docs/design/music.md, Downloads and the smart
//! cache; docs/design/storage.md, Kept on this device). Music says which
//! stored files a thing is; the device brings and keeps them. The player reads
//! them through storage as ever, and so does the queue's own cache, which is
//! what plays while Commonty is locked.
use crate::music::{opened, refresh_library, Store};
use commonty_app_device::device::{now, Device};
use commonty_music_store::{Blobs, Kept, Mine};
use serde_json::json;
use std::collections::HashSet;

pub fn kept_files(device: &Device, id: &str) -> Result<Option<Vec<String>>, String> {
    let Some(what) = Kept::parse(id) else { return Ok(None) };
    let store = Store(device);
    let o = opened(device)?;
    let (empty, files) = {
        let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
        let empty = m.tracks().next().is_none();
        (empty, m.files_of(&what))
    };
    if empty && !store.list("music/t/")?.is_empty() {
        // else what is kept would be let go of as gone
        return Err("the library is not read here yet".into());
    }
    let Some(files) = files else { return Ok(None) };
    // one not made, or not come yet, is no file: the next look has it
    let there: HashSet<String> = ["music/o/", "music/c/", "music/l/", "music/art/"].iter().map(|p| store.list(p)).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().map(|(n, _)| n).collect();
    Ok(Some(files.into_iter().filter(|f| there.contains(f)).collect()))
}

/// After an unlock and a sync that brought something of Music's: where
/// something is kept the library is read again, so that a new song follows
/// without Music being opened
pub fn read_again(device: &Device) {
    let done = (|| -> Result<(), String> {
        let said = device.here(&json!({ "do": "list" }))?;
        if !said["things"].as_array().into_iter().flatten().any(|t| t["app"] == "music") { return Ok(()); }
        let store = Store(device);
        refresh_library(&opened(device)?.lib, &store, &Mine(&store), now() as i64)
    })();
    if let Err(e) = done { eprintln!("music: what is kept here not read again: {e}"); }
    device.here_soon();
}
