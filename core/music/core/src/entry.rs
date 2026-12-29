//! A track entry (music.md, The library): one object per file, written
//! only when it changes.
use crate::tags::{Codec, Container, Read, Tags};
use serde::{Deserialize, Serialize};

/// A lossy original at or under this rate (kbit/s) plays as it is
/// everywhere: no small copy is made (music.md, Quality).
pub const SMALL_ENOUGH: u32 = 160;
/// The small copy's rate, kbit/s (Opus, VBR, 48 kHz).
pub const SMALL_RATE: u32 = 128;

/// How loud a song was measured to be, written as ReplayGain's tags are:
/// hundredths of a decibel, and millionths of full scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loud {
    pub gain: i32,
    pub peak: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    /// its own random id (`music/t/<id>`)
    pub id: String,
    /// the original: its content name and size
    pub original: String,
    pub size: u64,
    pub container: Container,
    pub codec: Codec,
    pub rate: u32,
    pub channels: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<u32>,
    #[serde(default)]
    pub delay: u32,
    #[serde(default)]
    pub padding: u32,
    /// the tags as read from the file
    pub read: Tags,
    /// what a person with the edit right changed; set fields win
    #[serde(default)]
    pub edited: Tags,
    /// the small copy's content name, once made
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub small: Option<String>,
    /// the cover's picture name (`music/art/<name>`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art: Option<String>,
    /// lyrics kept with it (`music/l/<id>`)
    #[serde(default)]
    pub lyrics: bool,
    /// measured as it was added, when its tags do not say it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loud: Option<Loud>,
    /// when added, seconds since 1970
    pub added: i64,
}

impl Track {
    pub fn from_read(id: &str, original: &str, size: u64, r: &Read, added: i64) -> Track {
        Track {
            id: id.into(),
            original: original.into(),
            size,
            container: r.container,
            codec: r.codec,
            rate: r.rate,
            channels: r.channels,
            depth: r.depth,
            length_ms: r.length_ms,
            bitrate: r.bitrate,
            delay: r.delay,
            padding: r.padding,
            read: r.tags.clone(),
            edited: Tags::default(),
            small: None,
            art: None,
            lyrics: !r.lyrics.synced.is_empty() || r.lyrics.plain.is_some(),
            loud: None,
            added,
        }
    }

    /// The tags shown: edits over what was read.
    pub fn tags(&self) -> Tags {
        let mut t = self.edited.clone();
        t.fill(&self.read);
        t
    }

    /// The tags the player evens songs out by: what was measured where they
    /// say nothing.
    pub fn level(&self) -> Tags {
        let mut t = self.tags();
        if let Some(l) = self.loud.filter(|_| t.rg_track_gain.is_none() && t.rg_album_gain.is_none()) {
            (t.rg_track_gain, t.rg_track_peak) = (Some(l.gain), Some(l.peak));
        }
        t
    }

    /// Whether a small copy is wanted: lossless, or lossy above
    /// `SMALL_ENOUGH`.
    pub fn wants_small(&self) -> bool {
        if self.codec.lossless() {
            return true;
        }
        match self.bitrate {
            Some(b) => b > SMALL_ENOUGH,
            None => false,
        }
    }

    /// The title shown: the tag, else nothing (the window shows the file's
    /// name it was added from).
    pub fn title(&self) -> Option<String> {
        self.tags().title
    }

    pub fn length_s(&self) -> u32 {
        self.length_ms.map(|m| (m / 1000).min(u64::from(u32::MAX)) as u32).unwrap_or(0)
    }
}

/// A reference to a track in some library: its space ("me", or an
/// organisation's id) and its id. Playlists, history and marks hold these.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TrackRef {
    pub space: String,
    pub id: String,
}

impl TrackRef {
    pub fn new(space: &str, id: &str) -> TrackRef {
        TrackRef { space: space.into(), id: id.into() }
    }
}
