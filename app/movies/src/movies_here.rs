//! Films and episodes kept on this device (docs/design/movies.md, Downloads;
//! docs/design/storage.md, Kept on this device). Movies says which stored
//! files a thing is; the device brings and keeps them. What Movies downloaded
//! by itself before that is taken over here, and lost to nobody: its old parts
//! play until all of it is kept the new way. A family's library still has
//! Movies' own downloads.
use crate::movies::{opened, refresh, Store, ME};
use commonty_app_device::device::Device;
use commonty_app_device::here::Named;
use commonty_movies_store::{Blobs, Kept, Mine};
use serde_json::json;
use std::collections::HashSet;

const APP: &str = "movies";

pub fn kept_files(device: &Device, id: &str) -> Result<Option<Vec<String>>, String> {
    let Some(what) = Kept::parse(id) else { return Ok(None) };
    let store = Store(device);
    let o = opened(device, ME)?;
    let files = {
        let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
        if m.library().videos.is_empty() {
            drop(m);
            if !store.list("movies/v/")?.is_empty() {
                // else what is kept would be let go of as gone
                return Err("the library is not read here yet".into());
            }
            return Ok(None);
        }
        m.files_of(&what)
    };
    let Some(files) = files else { return Ok(None) };
    // one that has not come yet is no file: the next look has it
    let there: HashSet<String> = ["movies/o/", "movies/s/"].iter().map(|p| store.list(p)).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().map(|(n, _)| n).collect();
    Ok(Some(files.into_iter().filter(|f| there.contains(f)).collect()))
}

// the ids of what is kept here of Movies'
fn listed(device: &Device) -> Result<HashSet<String>, String> {
    let said = device.here(&json!({ "do": "list" }))?;
    Ok(said["things"].as_array().into_iter().flatten().filter(|t| t["app"] == APP).filter_map(|t| t["id"].as_str().map(str::to_string)).collect())
}

/// After an unlock and a sync that brought something of Movies': the library
/// read again, so that a new episode follows without Movies being opened
pub fn read_again(device: &Device) {
    let done = (|| -> Result<(), String> {
        // only where something is kept: else Movies reads it once it is opened
        let used = device.dir.join("movies").join("cache").exists();
        if !used && listed(device)?.is_empty() { return Ok(()); }
        let o = opened(device, ME)?;
        if listed(device)?.is_empty() && o.lib.read().unwrap_or_else(|e| e.into_inner()).downloads().is_empty() { return Ok(()); }
        let store = Store(device);
        refresh(&o, &store, &Mine(&store))?;
        crate::movies::see_trash(device, &o);
        take_over(device)
    })();
    if let Err(e) = done { eprintln!("movies: what is kept here not read again: {e}"); }
    device.here_soon();
}

/// What Movies downloaded by itself becomes kept as every app's things are,
/// and its old parts go once all of a video is there, or the person let go of it
pub fn take_over(device: &Device) -> Result<(), String> {
    let o = opened(device, ME)?;
    if o.lib.read().unwrap_or_else(|e| e.into_inner()).downloads().is_empty() { return Ok(()); }
    // in a shared space nothing of one's own is kept: the next time
    let over = if device.settings().space.is_some() { Vec::new() } else { o.lib.read().unwrap_or_else(|e| e.into_inner()).taken_over() };
    if !over.is_empty() {
        let mut things: Vec<Named> = Vec::new();
        for (_, what, title) in &over {
            let id = what.id();
            if !things.iter().any(|t| t.id == id) { things.push(Named { app: APP.into(), id, title: title.clone() }); }
        }
        device.here_keep(things)?;
        let moved: Vec<(String, Kept)> = over.into_iter().map(|(v, what, _)| (v, what)).collect();
        o.lib.write().unwrap_or_else(|e| e.into_inner()).download_moved(&moved)?;
    }
    let listed = listed(device)?;
    let c = device.read_copy()?;
    let done: Vec<String> = {
        let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
        m.downloads().iter().filter(|(_, d)| d.moved).filter(|(v, d)| {
            if !listed.contains(&d.kept_as) { return true; }
            // no longer one of what is kept: watched, with those going by themselves
            let is = Kept::parse(&d.kept_as).and_then(|k| m.kept_videos(&k).map(|l| l.iter().any(|x| x.id == **v)));
            if is == Some(false) { return true; }
            m.stored_video(v).is_some_and(|f| c.pieces_of(&f).is_ok_and(|p| !p.is_empty()) && c.not_here(&f).is_ok_and(|l| l.is_empty()))
        }).map(|(v, _)| v.clone()).collect()
    };
    for v in done { o.lib.write().unwrap_or_else(|e| e.into_inner()).download_remove(&v)?; }
    Ok(())
}

/// `video` was watched to the end, with "Remove once watched": it alone is let
/// go of; a season and a show's next episodes are looked at again
pub fn watched(device: &Device, video: &str) -> Result<(), String> {
    let o = opened(device, ME)?;
    let goes = {
        let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
        if !m.prefs().auto_remove || !commonty_movies_core::progress::watched(m.records()).contains(video) { return Ok(()); }
        let film = m.library().videos.get(video).map(|v| Kept::Film(v.title.clone()));
        [film.filter(|f| m.kept_videos(f).is_some_and(|l| l.iter().any(|v| v.id == video))), Some(Kept::Video(video.to_string()))]
    };
    let here = listed(device)?;
    let goes: Vec<Named> = goes.into_iter().flatten().map(|k| k.id()).filter(|id| here.contains(id)).map(|id| Named { app: APP.into(), id, title: String::new() }).collect();
    if !goes.is_empty() { device.here_let_go(&goes)?; }
    device.here_soon();
    Ok(())
}

/// One video asked for by itself, as an earlier window does
pub fn keep_one(device: &Device, video: &str) -> Result<(), String> {
    let o = opened(device, ME)?;
    let title = {
        let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
        let v = m.library().videos.get(video).ok_or("no such video")?;
        m.library().titles.get(&v.title).map_or_else(|| v.name.clone(), |t| t.name.clone())
    };
    device.here_keep(vec![Named { app: APP.into(), id: Kept::Video(video.to_string()).id(), title }])
}
