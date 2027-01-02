//! The timeline's index (photos.md, Browsing): small, fixed-size entries in
//! one shard a month, newest first, and a summary of the months, loaded
//! first. A screen of thumbnails needs only its months' shards, and a month
//! changed is the only shard written again.

use crate::dates::{self, Date, Sure};

pub const ENTRY: usize = 64;
const SUMMARY_MAGIC: &[u8; 4] = b"CPS2";
const SHARD_MAGIC: &[u8; 4] = b"CPM2";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Media {
    Photo = 0,
    Video = 1,
    Raw = 2,
    Animated = 3,
    MotionPhoto = 4,
}
impl Media {
    fn from(b: u8) -> Option<Media> {
        Some(match b { 0 => Media::Photo, 1 => Media::Video, 2 => Media::Raw, 3 => Media::Animated, 4 => Media::MotionPhoto, _ => return None })
    }
}

pub const FAVOURITE: u8 = 1;
pub const SCREENSHOT: u8 = 2;
pub const HAS_PLACE: u8 = 4;
pub const EDITED: u8 = 8;
pub const ARCHIVED: u8 = 16;
// how sure the date is, in the flags' upper three bits: every flag above is below them
const SURE: u32 = 5;

/// One photo or video on the timeline, by its entry's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: [u8; 32],
    // when it was taken, seconds since 1970 UTC, and the offset of where
    pub taken: i64,
    pub offset_minutes: i16,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    pub media: Media,
    pub flags: u8,
    pub sure: Sure,
    // a video's length, in milliseconds
    pub duration_ms: u32,
}

impl Entry {
    /// The heading it shows under, where it was taken: 202612 for December
    /// 2026, others for a date that is less sure (`dates::heading`).
    pub fn month(&self) -> u32 { dates::heading(&Date { taken: self.taken, offset: self.offset_minutes, sure: self.sure }) }
    // newest first; equal times by fingerprint, so every device orders alike
    fn order(a: &Entry, b: &Entry) -> std::cmp::Ordering {
        b.taken.cmp(&a.taken).then(a.id.cmp(&b.id))
    }
    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.id);
        out.extend_from_slice(&self.taken.to_be_bytes());
        out.extend_from_slice(&self.bytes.to_be_bytes());
        out.extend_from_slice(&self.width.to_be_bytes());
        out.extend_from_slice(&self.height.to_be_bytes());
        out.push(self.media as u8);
        out.push(self.flags & ((1 << SURE) - 1) | u8::from(self.sure) << SURE);
        out.extend_from_slice(&self.offset_minutes.to_be_bytes());
        out.extend_from_slice(&self.duration_ms.to_be_bytes());
    }
    fn read(b: &[u8]) -> Option<Entry> {
        let n8 = |i: usize| b.get(i..i + 8).and_then(|x| x.try_into().ok());
        let n4 = |i: usize| b.get(i..i + 4).and_then(|x| x.try_into().ok());
        Some(Entry {
            id: b.get(..32)?.try_into().ok()?,
            taken: i64::from_be_bytes(n8(32)?),
            bytes: u64::from_be_bytes(n8(40)?),
            width: u32::from_be_bytes(n4(48)?),
            height: u32::from_be_bytes(n4(52)?),
            media: Media::from(*b.get(56)?)?,
            flags: *b.get(57)? & ((1 << SURE) - 1),
            sure: Sure::from(*b.get(57)? >> SURE),
            offset_minutes: i16::from_be_bytes(b.get(58..60)?.try_into().ok()?),
            duration_ms: u32::from_be_bytes(n4(60)?),
        })
    }
}

// days since 1970-01-01 to (year, month, day) in the proleptic Gregorian calendar
pub fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Newest first, as the timeline shows them: by heading, then by date.
pub fn newest(a: &Entry, b: &Entry) -> std::cmp::Ordering {
    dates::rank(b.month()).cmp(&dates::rank(a.month())).then(Entry::order(a, b))
}

/// A month's shard: its entries, newest first.
pub fn shard(entries: &[Entry]) -> Vec<u8> {
    let mut sorted = entries.to_vec();
    sorted.sort_by(Entry::order);
    let mut out = Vec::with_capacity(8 + sorted.len() * ENTRY);
    out.extend_from_slice(SHARD_MAGIC);
    out.extend_from_slice(&(sorted.len() as u32).to_be_bytes());
    for e in &sorted { e.write(&mut out); }
    out
}

pub fn read_shard(b: &[u8]) -> Result<Vec<Entry>, String> {
    if b.get(..4) != Some(SHARD_MAGIC) { return Err("not a month of the timeline".into()); }
    let n = u32::from_be_bytes(b.get(4..8).ok_or("short")?.try_into().map_err(|_| "short")?) as usize;
    if b.len() != 8 + n * ENTRY { return Err("a damaged month of the timeline".into()); }
    b[8..].chunks(ENTRY).map(|c| Entry::read(c).ok_or_else(|| "a damaged entry".to_string())).collect()
}

/// One month in the summary: how many, and the hash of its shard, so a
/// device knows which months to fetch again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Month {
    pub month: u32,
    pub count: u32,
    pub hash: [u8; 32],
}

/// A month of a view, and how many of its photos are in it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count { pub month: u32, pub count: u32 }

/// Every month's shard and the summary, newest month first.
pub fn build(entries: &[Entry]) -> (Vec<u8>, Vec<(u32, Vec<u8>)>) {
    let mut months: std::collections::BTreeMap<u32, Vec<Entry>> = Default::default();
    for e in entries { months.entry(e.month()).or_default().push(*e); }
    let mut shards: Vec<(u32, Vec<u8>)> = months.iter().map(|(m, es)| (*m, shard(es))).collect();
    shards.sort_by_key(|(m, _)| std::cmp::Reverse(dates::rank(*m)));
    let summary = summary(&shards.iter().map(|(m, s)| Month { month: *m, count: ((s.len() - 8) / ENTRY) as u32, hash: *blake3::hash(s).as_bytes() }).collect::<Vec<_>>());
    (summary, shards)
}

pub fn summary(months: &[Month]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + months.len() * 40);
    out.extend_from_slice(SUMMARY_MAGIC);
    out.extend_from_slice(&(months.len() as u32).to_be_bytes());
    for m in months {
        out.extend_from_slice(&m.month.to_be_bytes());
        out.extend_from_slice(&m.count.to_be_bytes());
        out.extend_from_slice(&m.hash);
    }
    out
}

pub fn read_summary(b: &[u8]) -> Result<Vec<Month>, String> {
    if b.get(..4) != Some(SUMMARY_MAGIC) { return Err("not a timeline summary".into()); }
    let n = u32::from_be_bytes(b.get(4..8).ok_or("short")?.try_into().map_err(|_| "short")?) as usize;
    if b.len() != 8 + n * 40 { return Err("a damaged timeline summary".into()); }
    Ok(b[8..].chunks(40).map(|c| Month {
        month: u32::from_be_bytes(c[..4].try_into().unwrap_or_default()),
        count: u32::from_be_bytes(c[4..8].try_into().unwrap_or_default()),
        hash: c[8..40].try_into().unwrap_or_default(),
    }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(i: u8, taken: i64) -> Entry {
        Entry { id: [i; 32], taken, offset_minutes: -300, bytes: 1000 + u64::from(i), width: 4000, height: 3000,
            media: Media::Photo, flags: FAVOURITE, sure: Sure::Minute, duration_ms: 0 }
    }

    #[test]
    fn a_flag_and_how_sure_the_date_is_never_read_as_each_other() {
        let all: Vec<Entry> = (0..7u8).flat_map(|s| [0, ARCHIVED, FAVOURITE | SCREENSHOT | HAS_PLACE | EDITED | ARCHIVED].map(|flags| (s, flags)))
            .enumerate().map(|(i, (s, flags))| Entry { flags, sure: Sure::from(s), ..e(i as u8, 1_796_200_000) }).collect();
        // (they stand in the order of days, over more than one heading)
        let mut back: Vec<_> = build(&all).1.iter().flat_map(|s| read_shard(&s.1).unwrap()).collect();
        back.sort_by_key(|e| e.id);
        assert_eq!(back, all);
    }

    #[test]
    fn months_are_where_the_photo_was_taken_and_newest_first() {
        // 2026-12-01 03:00 UTC is still November in New York
        assert_eq!(e(1, 1_796_094_000).month(), 202611);
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(-1), (1969, 12, 31));
        assert_eq!(civil(20_454), (2026, 1, 1));
        let all = [e(1, 1_796_094_000), e(2, 1_796_200_000), e(3, 1_790_000_000), e(4, 1_796_200_000)];
        let (summary, shards) = build(&all);
        let months = read_summary(&summary).unwrap();
        assert_eq!(months.iter().map(|m| (m.month, m.count)).collect::<Vec<_>>(), [(202612, 2), (202611, 1), (202609, 1)]);
        let dec = read_shard(&shards[0].1).unwrap();
        assert_eq!(dec.iter().map(|x| x.id[0]).collect::<Vec<_>>(), [2, 4]);
        assert_eq!(dec[0], all[1]);
        assert_eq!(months[0].hash, *blake3::hash(&shards[0].1).as_bytes());
    }

    #[test]
    fn a_damaged_index_is_refused() {
        let s = shard(&[e(1, 5)]);
        assert!(read_shard(&s[..s.len() - 1]).is_err());
        let mut bad = s.clone();
        bad[8 + 56] = 99;
        assert!(read_shard(&bad).is_err());
        assert!(read_summary(b"CPS1\0\0\0\x01").is_err());
        assert_eq!(s.len(), 8 + ENTRY);
    }

    #[test]
    fn a_hundred_thousand_photos_index_in_a_few_megabytes() {
        let all: Vec<Entry> = (0..100_000u32).map(|i| Entry { id: *blake3::hash(&i.to_be_bytes()).as_bytes(),
            taken: 1_500_000_000 + i64::from(i) * 3_000, ..e(0, 0) }).collect();
        let (summary, shards) = build(&all);
        assert!(summary.len() < 8 * 1024, "the summary loads first: {} bytes", summary.len());
        assert!(shards.iter().map(|(_, s)| s.len()).sum::<usize>() < 7 << 20, "the whole index in under 7 MB");
        assert_eq!(shards.iter().map(|(_, s)| s.len()).sum::<usize>(), shards.len() * 8 + 100_000 * ENTRY);
    }
}
