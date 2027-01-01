//! What a link to a playlist shows to people without Commonty (links.md,
//! Music): the list of its songs in words, and nothing of the library: no
//! sound, no cover, no id of anything stored.
use crate::music::{as_said, library_now, of_others};
use commonty_app_device::device::Device;
use commonty_app_device::links::{From, Want, WHOLE};
use serde::Serialize;

/// One song as a stranger reads it: these four and no more.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Said {
    pub title: String,
    pub artist: String,
    pub album: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
}

/// The page's name for the list it draws, beside `whole`, the text one saves.
const SONGS: &str = "songs";

/// `from`: `playlist/<id>`, one.
pub(crate) fn linked(device: &Device, from: &[String]) -> Result<(String, Vec<Want>), String> {
    let [one] = from else { return Err("say which playlist".into()) };
    let id = one.strip_prefix("playlist/").ok_or("say which playlist")?;
    let lib = library_now(device)?;
    let lib = lib.read().unwrap_or_else(|e| e.into_inner());
    let list = lib.playlist(id).ok_or("this playlist is not here")?;
    let songs = as_said(&lib, list);
    if list.deleted || songs.is_empty() {
        return Ok((list.name.clone(), Vec::new()));
    }
    let drawn = serde_json::to_vec(&songs).map_err(|e| e.to_string())?;
    let text = text(&songs);
    // the same songs are the same bytes: named by them
    let version = blake3::hash(&[&drawn[..], text.as_bytes()].concat()).to_hex().to_string();
    let name = format!("{}.txt", list.name.replace(['/', '\\'], "_"));
    let size = text.len() as u64;
    let made = move |_: &Device| Ok(vec![(WHOLE.to_string(), text.clone().into_bytes()), (SONGS.to_string(), drawn.clone())]);
    Ok((list.name.clone(), vec![Want { name, version, thing: None, size, about: serde_json::json!({ "songs": songs.len() }), from: From::Made(Box::new(made)) }]))
}

/// The songs of a list that are in a library others share are not one person's
/// to tell of: how many a link leaves out, for the person alone.
pub(crate) fn leaves(device: &Device, from: &[String]) -> Option<String> {
    let [one] = from else { return None };
    match of_others(device, one.strip_prefix("playlist/")?).ok()? {
        0 => None,
        1 => Some("1 song is from a shared library, so the link leaves it out".into()),
        n => Some(format!("{n} songs are from a shared library, so the link leaves them out")),
    }
}

/// `Artist - Title`, a line for each: what other players and Commonty's own
/// playlist import read.
fn text(songs: &[Said]) -> String {
    let line = |s: &Said| if s.artist.is_empty() { s.title.clone() } else { format!("{} - {}", s.artist, s.title) };
    songs.iter().map(|s| line(s).replace(|c: char| c.is_control(), " ") + "\n").collect()
}
