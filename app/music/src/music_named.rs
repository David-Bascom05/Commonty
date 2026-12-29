//! The library's songs as files with names a person reads, for Files
//! (docs/design/files.md, Apps' folders): "Music/Low Tide/Harbour/01 Slack water.flac".
//! Made from the library's own records, tags as last edited; what is stored
//! is neither renamed nor moved. Trash is not in it.
use commonty_app_core::names;
use commonty_music_core::entry::Track;
use commonty_music_core::group::album_artist;
use commonty_music_core::tags::Container;

/// Each with its whole name
pub fn named<'a>(tracks: impl Iterator<Item = &'a Track>) -> Vec<(String, &'a Track)> {
    let mut all: Vec<&Track> = tracks.collect();
    // of one name, the first added keeps the plain one
    all.sort_by(|a, b| a.added.cmp(&b.added).then_with(|| a.id.cmp(&b.id)));
    let plain: Vec<String> = all.iter().map(|t| {
        let tags = t.tags();
        let word = |w: &str, none: &str| names::one_name(w).unwrap_or_else(|| none.into());
        let artist = word(&album_artist(&tags), "Unknown artist");
        let album = word(tags.album.as_deref().unwrap_or_default(), "Unknown album");
        let title = word(tags.title.as_deref().unwrap_or_default(), "Untitled");
        let number = match (tags.disc.filter(|_| tags.discs.is_some_and(|n| n > 1) || tags.disc > Some(1)), tags.track) {
            (Some(d), Some(n)) => format!("{d}-{n:02} "),
            (None, Some(n)) => format!("{n:02} "),
            _ => String::new(),
        };
        let end = match t.container {
            Container::Mp3 => ".mp3",
            Container::Mp4 => ".m4a",
            Container::Flac => ".flac",
            Container::Ogg => ".ogg",
            Container::Wav => ".wav",
            Container::Aiff => ".aiff",
            Container::Unknown => "",
        };
        format!("Music/{artist}/{album}/{number}{title}{end}")
    }).collect();
    names::told_apart(plain).into_iter().zip(all).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_music_core::tags::{Codec, Tags};

    fn track(id: &str, container: Container, read: Tags) -> Track {
        Track { id: id.into(), original: id.into(), size: 5, container, codec: Codec::Flac, rate: 44_100, channels: 2, depth: None, length_ms: None, bitrate: None,
            delay: 0, padding: 0, read, edited: Tags::default(), small: None, art: None, lyrics: false, loud: None, added: 1 }
    }
    fn tags(title: &str, artist: &str, album: &str, track: Option<u16>) -> Tags {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
        Tags { title: some(title), artists: some(artist).into_iter().collect(), album: some(album), track, ..Tags::default() }
    }

    #[test]
    fn a_song_is_in_its_artists_and_albums_folder_by_its_number_and_title() {
        let mut edited = track("3", Container::Mp4, tags("typo", "AC/DC", "Live", Some(2)));
        (edited.edited.title, edited.read.disc) = (Some("Thunder".into()), Some(2));
        let all = [track("1", Container::Flac, tags("Slack water", "Low Tide", "Harbour", Some(1))), track("2", Container::Mp3, tags("Slack water", "Low Tide", "Harbour", Some(1))),
            edited, track("4", Container::Unknown, Tags::default()), track("5", Container::Unknown, Tags::default())];
        let got: Vec<String> = named(all.iter()).into_iter().map(|(n, _)| n).collect();
        assert_eq!(got, ["Music/Low Tide/Harbour/01 Slack water.flac", "Music/Low Tide/Harbour/01 Slack water.mp3", "Music/AC-DC/Live/2-02 Thunder.m4a",
            "Music/Unknown artist/Unknown album/Untitled", "Music/Unknown artist/Unknown album/Untitled (2)"]);
    }
}
