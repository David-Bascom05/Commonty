//! The person's private listening history (music.md, History): a line per
//! play longer than half the track or four minutes, each device appending
//! its own month's object in the person's own storage, so nothing
//! conflicts. Everything shown from it is computed on the device; nothing
//! is ever sent anywhere.
use crate::entry::{Track, TrackRef};
use crate::tags::Tags;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A play counts past this share of the track (per mille)…
pub const COUNT_PERMILLE: u64 = 500;
/// …or past this many seconds, whatever the track's length.
pub const COUNT_SECS: u32 = 240;
/// Most lines one device keeps in one month's object.
pub const MAX_LINES: usize = 100_000;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Play {
    /// when it started, seconds since 1970
    pub at: i64,
    pub track: TrackRef,
    /// seconds played
    pub secs: u32,
    pub device: String,
}

/// Whether a play of `secs` of a track `len` seconds long is a line.
pub fn counts(len: u32, secs: u32) -> bool {
    secs >= COUNT_SECS || (len > 0 && u64::from(secs) * 1000 > u64::from(len) * COUNT_PERMILLE)
}

/// Two copies of the same lines (a device's object read twice, or a
/// month's objects from every device), put together: every line once,
/// oldest first.
pub fn merge(a: &[Play], b: &[Play]) -> Vec<Play> {
    let set: BTreeSet<&Play> = a.iter().chain(b).collect();
    let mut v: Vec<Play> = set.into_iter().cloned().collect();
    v.sort_by(|x, y| x.at.cmp(&y.at).then_with(|| x.cmp(y)));
    v
}

/// The month ("2026-12") a time falls in, in UTC.
pub fn month(at: i64) -> String {
    let (y, m, _) = civil(at.div_euclid(86_400));
    format!("{y:04}-{m:02}")
}

pub fn year_of(at: i64) -> i32 {
    civil(at.div_euclid(86_400)).0 as i32
}

/// Days since 1970 as (year, month, day): Howard Hinnant's civil_from_days.
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// The tracks played most recently, each once, newest first.
pub fn recent(plays: &[Play], n: usize) -> Vec<TrackRef> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut sorted: Vec<&Play> = plays.iter().collect();
    sorted.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.cmp(b)));
    for p in sorted {
        if out.len() == n {
            break;
        }
        if seen.insert(&p.track) {
            out.push(p.track.clone());
        }
    }
    out
}

/// The most played tracks with `from <= at < until`, most first; ties by
/// the latest play, then the reference.
pub fn most_played(plays: &[Play], from: i64, until: i64, n: usize) -> Vec<(TrackRef, u32)> {
    let mut counts: HashMap<&TrackRef, (u32, i64)> = HashMap::new();
    for p in plays.iter().filter(|p| p.at >= from && p.at < until) {
        let e = counts.entry(&p.track).or_insert((0, i64::MIN));
        e.0 += 1;
        e.1 = e.1.max(p.at);
    }
    let mut v: Vec<(&TrackRef, (u32, i64))> = counts.into_iter().collect();
    v.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(b.1 .1.cmp(&a.1 .1)).then(a.0.cmp(b.0)));
    v.into_iter().take(n).map(|(t, (c, _))| (t.clone(), c)).collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recap {
    pub year: i32,
    pub plays: u32,
    pub minutes: u64,
    pub days: u32,
    pub tracks: Vec<(TrackRef, u32)>,
    pub artists: Vec<(String, u32)>,
    pub albums: Vec<(String, u32)>,
    pub genres: Vec<(String, u32)>,
}

fn top(m: HashMap<String, u32>, n: usize) -> Vec<(String, u32)> {
    let mut v: Vec<(String, u32)> = m.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v.truncate(n);
    v
}

/// The yearly recap, from the year's lines and the libraries' tracks (a
/// track since removed still counts in the totals, without its names).
pub fn recap(plays: &[Play], year: i32, tracks: &HashMap<TrackRef, &Track>) -> Recap {
    let (from, until) = year_bounds(year);
    Recap { year, ..listening(plays, from, until, &|t| tracks.get(t).map(|t| t.tags())) }
}

/// The same for any time, `from <= at < until`: `tags` says what a song is
/// called. Its `year` is not said.
pub fn listening(plays: &[Play], from: i64, until: i64, tags: &dyn Fn(&TrackRef) -> Option<Tags>) -> Recap {
    let mine: Vec<&Play> = plays.iter().filter(|p| p.at >= from && p.at < until).collect();
    let mut artists = HashMap::new();
    let mut albums = HashMap::new();
    let mut genres = HashMap::new();
    let mut days = BTreeSet::new();
    let mut minutes = 0u64;
    for p in &mine {
        days.insert(p.at.div_euclid(86_400));
        minutes += u64::from(p.secs);
        if let Some(tags) = tags(&p.track) {
            if let Some(a) = tags.artists.first() {
                *artists.entry(a.clone()).or_insert(0) += 1;
            }
            if let Some(a) = &tags.album {
                *albums.entry(a.clone()).or_insert(0) += 1;
            }
            for g in &tags.genres {
                *genres.entry(g.clone()).or_insert(0) += 1;
            }
        }
    }
    Recap {
        year: 0,
        plays: mine.len() as u32,
        minutes: minutes / 60,
        days: days.len() as u32,
        tracks: most_played(plays, from, until, 25),
        artists: top(artists, 10),
        albums: top(albums, 10),
        genres: top(genres, 5),
    }
}

/// The first second of a year and of the next.
pub fn year_bounds(year: i32) -> (i64, i64) {
    (days_from_civil(i64::from(year), 1, 1) * 86_400, days_from_civil(i64::from(year) + 1, 1, 1) * 86_400)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Plays within this many seconds of each other are one sitting, for
/// "played next to it".
pub const SITTING: i64 = 30 * 60;

/// "More like this": the tracks of the libraries scored against one, by
/// shared artists, shared genres, and how often the person played them in
/// the same sitting. The track itself is left out; best first.
pub fn more_like(of: &TrackRef, plays: &[Play], tracks: &HashMap<TrackRef, &Track>, n: usize) -> Vec<TrackRef> {
    let Some(base) = tracks.get(of) else { return Vec::new() };
    let bt = base.tags();
    let b_artists: BTreeSet<String> = bt.artists.iter().chain(&bt.album_artists).map(|a| crate::text::plain(a)).collect();
    let b_genres: BTreeSet<String> = bt.genres.iter().map(|g| crate::text::plain(g)).collect();
    let mut score: BTreeMap<&TrackRef, u32> = BTreeMap::new();
    for (r, t) in tracks {
        if r == of {
            continue;
        }
        let tg = t.tags();
        let shared_a = tg.artists.iter().chain(&tg.album_artists).map(|a| crate::text::plain(a)).collect::<BTreeSet<_>>().intersection(&b_artists).count() as u32;
        let shared_g = tg.genres.iter().map(|g| crate::text::plain(g)).collect::<BTreeSet<_>>().intersection(&b_genres).count() as u32;
        let s = shared_a * 30 + shared_g * 10;
        if s > 0 {
            score.insert(r, s);
        }
    }
    // next to it: each other track in a sitting with a play of it
    let mut sorted: Vec<&Play> = plays.iter().collect();
    sorted.sort_by_key(|p| p.at);
    let mut near: BTreeMap<&TrackRef, u32> = BTreeMap::new();
    for (i, p) in sorted.iter().enumerate() {
        if &p.track != of {
            continue;
        }
        for q in sorted[..i].iter().rev().take_while(|q| p.at - q.at <= SITTING).chain(sorted[i + 1..].iter().take_while(|q| q.at - p.at <= SITTING)) {
            if &q.track != of && tracks.contains_key(&q.track) {
                *near.entry(&q.track).or_insert(0) += 1;
            }
        }
    }
    for (r, c) in near {
        *score.entry(r).or_insert(0) += c.min(10) * 15;
    }
    let mut v: Vec<(&TrackRef, u32)> = score.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    v.into_iter().take(n).map(|(r, _)| r.clone()).collect()
}

/// One device's month, as stored: the lines as JSON, oldest first.
pub fn encode(lines: &[Play]) -> Vec<u8> {
    serde_json::to_vec(lines).unwrap_or_default()
}

pub fn decode(b: &[u8]) -> Option<Vec<Play>> {
    let v: Vec<Play> = serde_json::from_slice(b).ok()?;
    (v.len() <= MAX_LINES).then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months() {
        assert_eq!(month(0), "1970-01");
        assert_eq!(month(1_766_275_200), "2025-12"); // 2025-12-21
        assert_eq!(month(-1), "1969-12");
        assert_eq!(year_bounds(1970), (0, 31_536_000));
        let (a, b) = year_bounds(2024);
        assert_eq!((b - a) / 86_400, 366);
    }

    #[test]
    fn counting() {
        assert!(counts(200, 101));
        assert!(!counts(200, 100));
        assert!(counts(3600, 240));
        assert!(!counts(3600, 239));
        assert!(!counts(0, 10));
    }
}
