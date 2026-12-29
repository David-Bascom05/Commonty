//! The Internet Archive's audio (music.md, free catalogues): searched by the
//! words the person typed (only those are sent), an item's files listed, a
//! file played by ranges from the Archive through the same range source
//! podcasts use. Nothing enters the library.
use crate::music_podcast::{self, Feeds};
use crate::music_remote::Remote;
use commonty_music_core::archive::{self, File, Item};
use commonty_music_core::entry::TrackRef;
use serde_json::{json, Value};
use std::sync::Arc;

fn item_json(i: &Item) -> Value { json!({ "id": i.id, "title": i.title, "creator": i.creator }) }
fn file_json(f: &File) -> Value { json!({ "name": f.name, "title": f.title, "track": f.track, "seconds": f.seconds, "format": f.format }) }

pub(crate) fn search(web: &dyn Feeds, words: &str) -> Result<Value, String> {
    if words.trim().is_empty() { return Err("say what to search for".into()); }
    let items = archive::read_search(&web.text(&archive::search_url(words))?)?;
    Ok(json!({ "items": items.iter().map(item_json).collect::<Vec<_>>() }))
}

/// An item's files as the Archive last said them, kept a while in the sitting's memory: the page
/// of an item has them, and what is pressed on it asks nothing more of the Archive for them.
const KEEP_FOR: std::time::Duration = music_podcast::KEEP_FOR;

pub(crate) fn files(web: &dyn Feeds, hold: &dyn music_podcast::Ready, id: &str) -> Result<(Item, Vec<File>), String> {
    let url = archive::metadata_url(id).ok_or("not an item")?;
    if let Some((at, l)) = hold.files(id) { if at.elapsed() < KEEP_FOR { return Ok(l); } }
    let l = archive::read_item(&web.text(&url)?)?;
    hold.keep_files(id, l.clone());
    Ok(l)
}

pub(crate) fn item(web: &dyn Feeds, hold: &dyn music_podcast::Ready, id: &str) -> Result<Value, String> {
    let (item, files) = files(web, hold, id)?;
    Ok(json!({ "item": item_json(&item), "files": files.iter().map(file_json).collect::<Vec<_>>() }))
}

/// A file of an item made ready to play: opened by ranges and registered under an id the queue holds.
/// One that is ready already (asked for ahead, on a hover) is the one used: nothing is asked again.
pub(crate) fn prepare(web: &dyn Feeds, id: &str, name: &str, open: &dyn Fn(&str) -> std::io::Result<Remote>, ready: &dyn music_podcast::Ready) -> Result<(TrackRef, Arc<Remote>), String> {
    let key = format!("archive\n{id}\n{name}");
    let rid = music_podcast::stream_id(&key);
    if let Some((_, remote)) = ready.get(&rid) { return Ok((TrackRef::new(music_podcast::SPACE, &rid), remote)); }
    let (item, list) = files(web, ready, id)?;
    // only a file the Archive listed for the item is asked for
    let f = list.iter().find(|f| f.name == name).ok_or("no such file in that item")?;
    let url = archive::file_url(id, &f.name).ok_or("not a file of that item")?;
    let remote = Arc::new(open(&url).map_err(|e| e.to_string())?);
    let rid = music_podcast::register_stream(look(&item, f), remote.clone(), ready);
    Ok((TrackRef::new(music_podcast::SPACE, &rid), remote))
}

fn look(item: &Item, f: &File) -> music_podcast::Playing {
    let mime = match f.format.as_str() { "Ogg Vorbis" => "audio/ogg", "Flac" | "FLAC" | "24bit Flac" => "audio/flac", "WAVE" | "AIFF" => "audio/wav", _ => "audio/mpeg" };
    music_podcast::Playing {
        key: format!("archive\n{}\n{}", item.id, f.name), art: Some(cover_name(&item.id)), title: f.title.clone(), show: if item.creator.is_empty() { &item.title } else { &item.creator }.clone(), seconds: f.seconds, mime: Some(mime.into()), ..Default::default()
    }
}

/// All the files of an item made ready to play one after the other, and where `name` is among
/// them. Nothing is asked: the Archive has said their sizes. None where it has not said them all.
pub(crate) fn whole(web: &dyn Feeds, id: &str, name: &str, ready: &dyn music_podcast::Ready) -> Result<Option<(Vec<TrackRef>, usize)>, String> {
    let (item, list) = files(web, ready, id)?;
    let start = list.iter().position(|f| f.name == name).ok_or("no such file in that item")?;
    let agent = crate::music_remote::new_agent(true);
    let mut refs = Vec::new();
    for f in &list {
        let p = look(&item, f);
        let rid = music_podcast::stream_id(&p.key);
        if ready.get(&rid).is_none() {
            let url = archive::file_url(id, &f.name).ok_or("not a file of that item")?;
            let Some(Ok(r)) = f.bytes.map(|n| Remote::listed(&url, None, n, &agent)) else { return Ok(None) };
            music_podcast::register_stream(p, Arc::new(r), ready);
        }
        refs.push(TrackRef::new(music_podcast::SPACE, &rid));
    }
    Ok(Some((refs, start)))
}

/// A file made ready before it is pressed (the pointer is over it, or it is the next
/// one): opened, and the first seconds fetched.
pub(crate) fn warm(web: &dyn Feeds, id: &str, name: &str, open: &dyn Fn(&str) -> std::io::Result<Remote>, ready: &dyn music_podcast::Ready) -> Result<(), String> {
    if let Some((refs, at)) = whole(web, id, name, ready)? {
        let (_, remote) = ready.get(&refs[at].id).ok_or("not ready")?;
        ready.ahead(&remote);
        return remote.warm().map_err(|e| e.to_string());
    }
    let (_, remote) = prepare(web, id, name, open, ready)?;
    remote.prefetch(WARM_BYTES);
    Ok(())
}

use crate::music_podcast::WARM_BYTES;

// ---- the item's own picture

/// The name the window asks for a picture under.
pub(crate) fn cover_name(id: &str) -> String { format!("ia-{id}") }
/// The most one picture may be.
const MOST_PICTURE: u64 = 512 * 1024;

/// Whether the bytes are a picture a page may show (never a script).
pub(crate) fn is_picture(b: &[u8]) -> bool {
    b.starts_with(&[0xFF, 0xD8, 0xFF]) || b.starts_with(b"\x89PNG\r\n\x1a\n") || b.starts_with(b"GIF8") || (b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP")
}

/// An item's picture fetched once and kept in the sitting's memory.
pub(crate) fn cover(web: &dyn Feeds, hold: &dyn music_podcast::Ready, id: &str) -> Result<(), String> {
    let url = archive::cover_url(id).ok_or("not an item")?;
    if hold.picture(&cover_name(id)).is_some() { return Ok(()); }
    let bytes = web.picture(&url, MOST_PICTURE)?;
    if !is_picture(&bytes) { return Err("that is not a picture".into()); }
    hold.keep_picture(&cover_name(id), Arc::new(bytes));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    struct Table(BTreeMap<&'static str, String>, Mutex<Vec<String>>);
    impl Feeds for Table {
        fn text(&self, url: &str) -> Result<String, String> {
            self.1.lock().unwrap().push(url.to_string());
            self.0.iter().find(|(k, _)| url.contains(*k)).map(|(_, v)| v.clone()).ok_or_else(|| "404".into())
        }
    }
    fn table() -> Table {
        Table([
            ("advancedsearch", r#"{"response":{"docs":[{"identifier":"gd77","title":"Barton Hall","creator":"GD"}]}}"#.to_string()),
            ("metadata/gd77", r#"{"metadata":{"identifier":"gd77","title":"Barton Hall","creator":"GD"},"files":[{"name":"t1.mp3","format":"VBR MP3","title":"Opener","track":"1","length":"120"}]}"#.to_string()),
        ].into(), Default::default())
    }

    #[test]
    fn items_are_searched_listed_and_only_a_file_the_archive_listed_is_asked_for() {
        let t = table();
        let v = search(&t, " barton ").unwrap();
        assert_eq!(v["items"][0]["id"], "gd77");
        assert!(search(&t, "  ").is_err());
        let v = item(&t, &crate::music_podcast::tests::Kept::default(), "gd77").unwrap();
        assert_eq!((v["files"][0]["title"].as_str(), v["files"][0]["seconds"].as_u64()), (Some("Opener"), Some(120)));
        assert!(item(&t, &crate::music_podcast::tests::Kept::default(), "../x").is_err());
        let asked = t.1.lock().unwrap();
        assert!(asked.iter().all(|u| u.starts_with("https://archive.org/")), "{asked:?}");
        drop(asked);
        let open = |_: &str| -> std::io::Result<Remote> { Err(std::io::Error::other("not opened")) };
        // a name the Archive did not list, or one that climbs out of the item, is never opened
        let kept = crate::music_podcast::tests::Kept::default();
        assert!(prepare(&t, "gd77", "other.mp3", &open, &kept).err().unwrap().contains("no such file"));
        assert!(prepare(&t, "gd77", "../t1.mp3", &open, &kept).err().unwrap().contains("no such file"));
        assert_eq!(prepare(&t, "gd77", "t1.mp3", &open, &kept).err().unwrap(), "not opened");
    }

    // the files of an item one after the other, from the one pressed, when the Archive has said how long
    // each is; else the page goes from one to the next
    #[test]
    fn an_item_is_queued_whole_where_its_sizes_are_known() {
        let item = |second: &str| format!(r#"{{"metadata":{{"identifier":"gd77","title":"Barton Hall","creator":"GD"}},"files":[{{"name":"t1.mp3","format":"VBR MP3","title":"Opener","track":"1","size":"500000"}},{{"name":"t2.mp3","format":"VBR MP3","title":"Second","track":"2"{second}}}]}}"#);
        let (all, some) = (Table([("metadata/gd77", item(r#","size":"400000""#))].into(), Default::default()), Table([("metadata/gd77", item(""))].into(), Default::default()));
        let kept = crate::music_podcast::tests::Kept::default();
        let (refs, at) = whole(&all, "gd77", "t2.mp3", &kept).unwrap().unwrap();
        assert_eq!((refs.len(), at), (2, 1));
        assert_eq!(crate::music_podcast::who(&refs[0].id, &kept).unwrap().key, "archive\ngd77\nt1.mp3");
        assert!(whole(&all, "gd77", "other.mp3", &kept).is_err(), "a file the Archive did not list");
        assert!(whole(&some, "gd77", "t1.mp3", &crate::music_podcast::tests::Kept::default()).unwrap().is_none());
    }

    // what is asked of the Archive, and when: an item's files once, whatever is pressed on them;
    // a file made ready ahead costs nothing when it is pressed; a picture is a picture or nothing
    #[test]
    fn an_item_is_listed_once_a_file_made_ready_ahead_is_not_asked_again_and_a_picture_must_be_one() {
        let t = table();
        let hold = crate::music_podcast::tests::Kept::default();
        item(&t, &hold, "gd77").unwrap();
        item(&t, &hold, "gd77").unwrap();
        let asked = t.1.lock().unwrap().iter().filter(|u| u.contains("metadata/gd77")).count();
        assert_eq!(asked, 1, "the item's files were asked of the Archive once");
        let file = crate::music_remote::tests::data(crate::music_remote::BLOCK as usize * 3 + 99);
        let (url, hits) = crate::music_remote::tests::serve(file, true);
        let open = move |_: &str| Remote::open_with(&url, true);
        let kept = hold;
        warm(&t, "gd77", "t1.mp3", &open, &kept).unwrap();
        let after_warm = hits.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(after_warm, 2, "the first part came with the size, the second was fetched ahead");
        use commonty_music_core::source::RangeSource as _;
        let (r, remote) = prepare(&t, "gd77", "t1.mp3", &open, &kept).unwrap();
        let mut head = vec![0u8; 8192];
        assert_eq!(remote.read_at(0, &mut head).unwrap(), 8192);
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), after_warm, "pressing it asked nothing");
        assert_eq!(t.1.lock().unwrap().iter().filter(|u| u.contains("metadata/gd77")).count(), 1);
        let who = crate::music_podcast::who(&r.id, &kept).unwrap();
        assert_eq!((who.key.as_str(), who.art.as_deref()), ("archive\ngd77\nt1.mp3", Some("ia-gd77")));
        // a picture is kept once it is one; anything else is refused, and so is a name that is not an item
        struct Pics(Vec<u8>, Mutex<usize>);
        impl Feeds for Pics {
            fn text(&self, _: &str) -> Result<String, String> { Err("no".into()) }
            fn picture(&self, url: &str, _: u64) -> Result<Vec<u8>, String> { assert!(url.starts_with("https://archive.org/services/img/gd77")); *self.1.lock().unwrap() += 1; Ok(self.0.clone()) }
        }
        let jpeg = Pics(vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3], Mutex::new(0));
        let pics = crate::music_podcast::tests::Kept::default();
        cover(&jpeg, &pics, "gd77").unwrap();
        cover(&jpeg, &pics, "gd77").unwrap();
        assert_eq!(*jpeg.1.lock().unwrap(), 1, "asked once");
        assert_eq!(crate::music_podcast::Ready::picture(&pics, "ia-gd77").unwrap().len(), 7);
        let page = Pics(b"<svg onload=alert(1)>".to_vec(), Mutex::new(0));
        assert!(cover(&page, &pics, "gd77x").is_err() && crate::music_podcast::Ready::picture(&pics, "ia-gd77x").is_none(), "a page is not a picture");
        assert!(cover(&page, &pics, "../x").is_err());
    }

    // The press-to-sound time of a streamed file against the real Archive, phase by phase: the way it
    // was (a new connection and a redirect for every request, the item asked again on the press) and
    // the way it is (one connection kept, the first part with the size, the item and the start asked
    // ahead). Needs the network: `cargo test -p commonty-app-music --lib live_archive -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_archive_press_to_first_bytes() {
        use std::time::Instant;
        let id = std::env::var("ARCHIVE_ITEM").unwrap_or_else(|_| "georgeeverett_202604".into());
        let fresh = |url: &str, from: u64, to: u64| -> usize {
            let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).max_redirects(5).build().into();
            let mut r = agent.get(url).header("range", &format!("bytes={from}-{to}")).call().unwrap();
            r.body_mut().with_config().limit(crate::music_remote::BLOCK + 1024).read_to_vec().unwrap().len()
        };
        let (_, list) = files(&crate::music_podcast::Web, &crate::music_podcast::tests::Kept::default(), &id).unwrap();
        let f = list.iter().find(|f| f.name.to_lowercase().ends_with(".mp3") && f.bytes.unwrap_or(0) > 600_000).expect("an mp3");
        let url = archive::file_url(&id, &f.name).unwrap();
        let b = crate::music_remote::BLOCK;
        // before
        let t = Instant::now();
        let _ = crate::music_podcast::Web.text(&archive::metadata_url(&id).unwrap()).unwrap();
        let meta = t.elapsed();
        let t1 = Instant::now();
        fresh(&url, 0, 0);
        let probe = t1.elapsed();
        let t2 = Instant::now();
        fresh(&url, 0, b - 1);
        fresh(&url, b, 2 * b - 1);
        let blocks = t2.elapsed();
        eprintln!("before: item {meta:?} + size probe {probe:?} + two parts {blocks:?} = {:?}", t.elapsed());
        // after, asked ahead (the pointer over the row)
        let kept = crate::music_podcast::tests::Kept::default();
        let t = Instant::now();
        warm(&crate::music_podcast::Web, &id, &f.name, &crate::music_remote::Remote::open, &kept).unwrap();
        let ahead = t.elapsed();
        // then pressed
        let t = Instant::now();
        let (_, remote) = prepare(&crate::music_podcast::Web, &id, &f.name, &crate::music_remote::Remote::open, &kept).unwrap();
        use commonty_music_core::source::RangeSource as _;
        let mut head = vec![0u8; 64 * 1024];
        remote.read_at(0, &mut head).unwrap();
        let pressed = t.elapsed();
        eprintln!("after: asked ahead in {ahead:?} (item, first part, second part); the press itself, to the first bytes: {pressed:?}");
        // after, pressed cold (no hover): item cached from the page of the item, nothing ready
        let kept = crate::music_podcast::tests::Kept::default();
        let _ = files(&crate::music_podcast::Web, &kept, &id).unwrap();
        let t = Instant::now();
        let (_, remote) = prepare(&crate::music_podcast::Web, &id, &f.name, &crate::music_remote::Remote::open, &kept).unwrap();
        remote.read_at(0, &mut head).unwrap();
        eprintln!("after, cold press (the item's page was open): {:?}", t.elapsed());
    }
}
