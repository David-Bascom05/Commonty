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

pub(crate) fn files(web: &dyn Feeds, id: &str) -> Result<(Item, Vec<File>), String> {
    archive::read_item(&web.text(&archive::metadata_url(id).ok_or("not an item")?)?)
}

pub(crate) fn item(web: &dyn Feeds, id: &str) -> Result<Value, String> {
    let (item, files) = files(web, id)?;
    Ok(json!({ "item": item_json(&item), "files": files.iter().map(file_json).collect::<Vec<_>>() }))
}

/// A file of an item made ready to play: opened by ranges and registered under an id the queue holds.
pub(crate) fn prepare(web: &dyn Feeds, id: &str, name: &str, open: &dyn Fn(&str) -> std::io::Result<Remote>, ready: &dyn music_podcast::Ready) -> Result<(TrackRef, Arc<Remote>), String> {
    let (item, list) = files(web, id)?;
    // only a file the Archive listed for the item is asked for
    let f = list.iter().find(|f| f.name == name).ok_or("no such file in that item")?;
    let url = archive::file_url(id, &f.name).ok_or("not a file of that item")?;
    let remote = Arc::new(open(&url).map_err(|e| e.to_string())?);
    let mime = match f.format.as_str() { "Ogg Vorbis" => "audio/ogg", "Flac" | "FLAC" | "24bit Flac" => "audio/flac", "WAVE" | "AIFF" => "audio/wav", _ => "audio/mpeg" };
    let rid = music_podcast::register_stream(&format!("archive\n{id}\n{name}"), &f.title, if item.creator.is_empty() { &item.title } else { &item.creator }, Some(mime), f.seconds, remote.clone(), ready);
    Ok((TrackRef::new(music_podcast::SPACE, &rid), remote))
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
        let v = item(&t, "gd77").unwrap();
        assert_eq!((v["files"][0]["title"].as_str(), v["files"][0]["seconds"].as_u64()), (Some("Opener"), Some(120)));
        assert!(item(&t, "../x").is_err());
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
}
