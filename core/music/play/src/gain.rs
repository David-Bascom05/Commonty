//! ReplayGain (music.md, Playing): by track or by album, from the tags,
//! lowered when the peak says the gain would clip.
use commonty_music_core::tags::Tags;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Gain {
    Off,
    #[default]
    Track,
    Album,
}

/// The factor to multiply samples by. Track mode falls back to the album's
/// gain when the track has none, and album mode to the track's; the peak
/// paired with the gain used keeps the loudest sample at or under full
/// scale.
pub fn factor(mode: Gain, tags: &Tags) -> f32 {
    let track = (tags.rg_track_gain, tags.rg_track_peak);
    let album = (tags.rg_album_gain, tags.rg_album_peak);
    let (gain, peak) = match mode {
        Gain::Off => return 1.0,
        Gain::Track if track.0.is_some() => track,
        Gain::Track => album,
        Gain::Album if album.0.is_some() => album,
        Gain::Album => track,
    };
    let Some(g) = gain else { return 1.0 };
    let mut f = 10f64.powf(f64::from(g) / 100.0 / 20.0);
    if let Some(p) = peak.filter(|&p| p > 0) {
        let p = f64::from(p) / 1_000_000.0;
        if f * p > 1.0 {
            f = 1.0 / p;
        }
    }
    f as f32
}
