//! Matching a playlist line to a song in the person's libraries (music.md,
//! Playlist import), on the device: ISRC, then MusicBrainz recording id,
//! then plain artist and title with the length within three seconds, then
//! fuzzy with a confidence. Unmatched lines stay as placeholders.
use crate::entry::{Track, TrackRef};
use crate::text::{bare_title, likeness, plain};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Lengths this close (ms) count as the same recording.
pub const LENGTH_SLACK_MS: u64 = 3000;
/// The least confidence (of 1000) a fuzzy match is offered at.
pub const FUZZY_MIN: u32 = 750;

/// One line of an imported playlist.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    pub title: String,
    pub artist: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isrc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mb_recording: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Isrc,
    Recording,
    Exact,
    Fuzzy,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Match {
    pub track: TrackRef,
    pub how: How,
    /// 0 to 1000
    pub sure: u32,
}

struct Cand {
    r: TrackRef,
    artists: Vec<String>,
    title: String,
    album: Option<String>,
    length: Option<u64>,
}

/// The libraries' tracks, indexed for matching many lines.
pub struct Matcher {
    cands: Vec<Cand>,
    by_isrc: HashMap<String, Vec<usize>>,
    by_mbid: HashMap<String, Vec<usize>>,
    by_name: HashMap<(String, String), Vec<usize>>,
}

impl Matcher {
    pub fn new<'a>(tracks: impl IntoIterator<Item = (TrackRef, &'a Track)>) -> Matcher {
        let mut m = Matcher { cands: Vec::new(), by_isrc: HashMap::new(), by_mbid: HashMap::new(), by_name: HashMap::new() };
        for (r, t) in tracks {
            let tags = t.tags();
            let i = m.cands.len();
            let artists: Vec<String> = tags.artists.iter().chain(&tags.album_artists).map(|a| plain(a)).filter(|a| !a.is_empty()).collect();
            let title = bare_title(tags.title.as_deref().unwrap_or(""));
            if let Some(x) = &tags.isrc {
                m.by_isrc.entry(x.clone()).or_default().push(i);
            }
            if let Some(x) = &tags.mb_recording {
                m.by_mbid.entry(x.clone()).or_default().push(i);
            }
            for a in &artists {
                m.by_name.entry((a.clone(), title.clone())).or_default().push(i);
            }
            m.cands.push(Cand { r, artists, title, album: tags.album.as_deref().map(plain), length: t.length_ms });
        }
        m
    }

    fn near(&self, i: usize, w: &Wanted) -> bool {
        match (self.cands[i].length, w.length_ms) {
            (Some(a), Some(b)) => a.abs_diff(b) <= LENGTH_SLACK_MS,
            _ => true,
        }
    }

    /// The best match for one line, or none.
    pub fn find(&self, w: &Wanted) -> Option<Match> {
        let pick = |list: Option<&Vec<usize>>, how: How, sure: u32| {
            let list = list?;
            let i = list.iter().copied().find(|&i| self.near(i, w)).or_else(|| list.first().copied())?;
            Some(Match { track: self.cands[i].r.clone(), how, sure })
        };
        if let Some(x) = w.isrc.as_deref().and_then(crate::tags::isrc) {
            if let Some(m) = pick(self.by_isrc.get(&x), How::Isrc, 1000) {
                return Some(m);
            }
        }
        if let Some(x) = w.mb_recording.as_deref().and_then(crate::tags::mbid) {
            if let Some(m) = pick(self.by_mbid.get(&x), How::Recording, 1000) {
                return Some(m);
            }
        }
        let title = bare_title(&w.title);
        let artists: Vec<String> = split_artists(&w.artist);
        for a in &artists {
            if let Some(list) = self.by_name.get(&(a.clone(), title.clone())) {
                let mut best: Option<usize> = None;
                for &i in list {
                    if !self.near(i, w) {
                        continue;
                    }
                    // prefer the same album when the line names one
                    let same_album = w.album.as_deref().map(plain) == self.cands[i].album;
                    if best.is_none() || same_album {
                        best = Some(i);
                        if same_album {
                            break;
                        }
                    }
                }
                if let Some(i) = best {
                    return Some(Match { track: self.cands[i].r.clone(), how: How::Exact, sure: 950 });
                }
            }
        }
        // fuzzy: title likeness weighted over artist likeness, with the
        // length as a gate when both are known
        let mut best: Option<(u32, usize)> = None;
        for (i, c) in self.cands.iter().enumerate() {
            if !self.near(i, w) {
                continue;
            }
            let t = likeness(&title, &c.title);
            if t < 600 {
                continue;
            }
            let a = artists.iter().flat_map(|x| c.artists.iter().map(move |y| likeness(x, y))).max().unwrap_or(0);
            let sure = (t * 6 + a * 4) / 10;
            if best.is_none_or(|(s, _)| sure > s) {
                best = Some((sure, i));
            }
        }
        let (sure, i) = best?;
        (sure >= FUZZY_MIN).then(|| Match { track: self.cands[i].r.clone(), how: How::Fuzzy, sure: sure.min(940) })
    }
}

/// "A, B & C feat. D": each artist, plain.
pub fn split_artists(s: &str) -> Vec<String> {
    let mut out = vec![plain(s)];
    for part in s.split([',', ';', '/']).flat_map(|p| p.split(" & ")).flat_map(|p| p.split(" feat. ")).flat_map(|p| p.split(" ft. ")) {
        let p = plain(part);
        if !p.is_empty() && !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tags::{Codec, Container, Tags};

    fn track(id: &str, artist: &str, title: &str, len: u64) -> Track {
        Track {
            id: id.into(),
            original: "00".repeat(16),
            size: 1,
            container: Container::Flac,
            codec: Codec::Flac,
            rate: 44_100,
            channels: 2,
            depth: Some(16),
            length_ms: Some(len),
            bitrate: None,
            delay: 0,
            padding: 0,
            read: Tags { title: Some(title.into()), artists: vec![artist.into()], ..Default::default() },
            edited: Tags::default(),
            small: None,
            art: None,
            lyrics: false,
            loud: None,
            added: 0,
        }
    }

    #[test]
    fn order_of_matching() {
        let mut a = track("a", "The Beatles", "Yesterday (Remastered 2009)", 125_000);
        a.read.isrc = Some("GBAYE0601477".into());
        let b = track("b", "Simon & Garfunkel", "The Boxer", 308_000);
        let c = track("c", "Björk", "Jóga", 305_000);
        let m = Matcher::new([(TrackRef::new("me", "a"), &a), (TrackRef::new("fam", "b"), &b), (TrackRef::new("me", "c"), &c)]);
        let w = |artist: &str, title: &str, len: u64| Wanted { title: title.into(), artist: artist.into(), length_ms: Some(len), ..Default::default() };
        let x = m.find(&Wanted { isrc: Some("GB-AYE-06-01477".into()), ..w("x", "y", 1) }).unwrap();
        assert_eq!((x.track.id.as_str(), x.how), ("a", How::Isrc));
        let x = m.find(&w("Simon and Garfunkel", "The Boxer", 309_500)).unwrap();
        assert_eq!((x.track.space.as_str(), x.how), ("fam", How::Exact));
        let x = m.find(&w("Bjork", "Joga", 305_000)).unwrap();
        assert_eq!(x.how, How::Exact);
        let x = m.find(&w("Bjork", "Jogaa", 305_000)).unwrap();
        assert_eq!(x.how, How::Fuzzy);
        assert!(x.sure >= FUZZY_MIN && x.sure < 950);
        // the length out by more than three seconds is not the same recording
        assert!(m.find(&w("Simon & Garfunkel", "The Boxer", 400_000)).is_none());
        assert!(m.find(&w("Nobody", "Nothing like it", 100_000)).is_none());
    }
}
