//! The DIDL-Lite a renderer shows of what it plays: a title, an artist, an
//! album, a length and the kind of audio, escaped as text (never a library's
//! cover or file name: music.md, Sharing outside Commonty applies here too).

use crate::soap::clock;
use crate::xml::escape;

/// The audio's DLNA `protocolInfo` for a type.
pub fn protocol_info(mime: &str) -> String {
    let kind = match mime { "audio/mp4" | "audio/m4a" | "audio/aac" => "audio/mp4", "audio/ogg" | "audio/opus" => "audio/ogg", "audio/flac" | "audio/x-flac" => "audio/flac", "audio/wav" | "audio/x-wav" => "audio/wav", _ => "audio/mpeg" };
    format!("http-get:*:{kind}:*")
}

pub struct Item<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    pub mime: &'a str,
    pub length_ms: Option<u64>,
    /// the address it fetches this from
    pub uri: &'a str,
}

/// The item as a DIDL-Lite document.
pub fn item(i: &Item) -> String {
    let dur = i.length_ms.map(|ms| format!(" duration=\"{}\"", clock(ms))).unwrap_or_default();
    format!("<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\">\
<item id=\"1\" parentID=\"0\" restricted=\"1\"><dc:title>{}</dc:title><dc:creator>{}</dc:creator><upnp:artist>{}</upnp:artist><upnp:album>{}</upnp:album>\
<upnp:class>object.item.audioItem.musicTrack</upnp:class><res protocolInfo=\"{}\"{dur}>{}</res></item></DIDL-Lite>",
        escape(i.title), escape(i.artist), escape(i.artist), escape(i.album), escape(&protocol_info(i.mime)), escape(i.uri))
}
