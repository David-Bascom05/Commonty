// The size shown before a backup starts, the state a stopped backup resumes
// from, and the time-left estimate (device-backups.md, Running a backup).

use crate::bytes::RangeSet;
use crate::enc::{Reader, Writer};
use crate::store::{read_refs, write_refs, ChunkRef};
use crate::{corrupt, Result};
use std::collections::VecDeque;

// a chunk is kept as it is unless compressing saves this much
const KEEP_RAW_UNDER: f64 = 0.02;
pub const SAMPLE_BYTES: u64 = 64 << 20;
pub const SAMPLE_PIECE: u64 = 1 << 20;

#[derive(Clone, Copy, Debug, Default)]
pub struct SizeInput {
    pub used: u64,
    pub excluded: u64,
    // stored bytes per used byte, from the sample
    pub compression: f64,
    // share already stored (0 for a first backup; measured from the last otherwise)
    pub dedup: f64,
    // the space's ratio: k data pieces and m spares
    pub k: u32,
    pub m: u32,
    pub allowance: u64,
    pub stored_now: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SizeEstimate {
    pub to_read: u64,
    pub likely_stored: u64,
    // of the allowance, spares included
    pub takes: u64,
    pub left_after: u64,
    // how much is short when it does not fit; nothing starts then
    pub short: u64,
}

impl SizeEstimate {
    pub fn fits(&self) -> bool {
        self.short == 0
    }
}

pub fn estimate(i: &SizeInput) -> SizeEstimate {
    let to_read = i.used.saturating_sub(i.excluded);
    let likely = (to_read as f64 * i.compression.clamp(0.0, 1.0) * (1.0 - i.dedup.clamp(0.0, 1.0))).ceil() as u64;
    let k = i.k.max(1) as u128;
    let takes = (likely as u128 * (k + i.m as u128)).div_ceil(k) as u64;
    let free = i.allowance.saturating_sub(i.stored_now);
    SizeEstimate { to_read, likely_stored: likely, takes, left_after: free.saturating_sub(takes), short: takes.saturating_sub(free) }
}

// stored bytes per byte for sample pieces compressed as storage stores them
pub fn compression_ratio(pieces: &[&[u8]]) -> f64 {
    let (mut used, mut stored) = (0u64, 0u64);
    for p in pieces {
        used += p.len() as u64;
        let c = zstd::bulk::compress(p, 3).map(|c| c.len()).unwrap_or(p.len());
        let saved = 1.0 - c as f64 / p.len().max(1) as f64;
        stored += if saved < KEEP_RAW_UNDER { p.len() as u64 } else { c as u64 };
    }
    if used == 0 {
        1.0
    } else {
        stored as f64 / used as f64
    }
}

// where to read the 64 MiB sample from: whole pieces spread over the used map
pub fn sample_ranges(used: &RangeSet, rng: &mut crate::check::Rng) -> Vec<(u64, u64)> {
    let total = used.total();
    if total <= SAMPLE_BYTES {
        return used.iter().collect();
    }
    let n = SAMPLE_BYTES / SAMPLE_PIECE;
    let mut picks: Vec<u64> = (0..n).map(|_| rng.below(total / SAMPLE_PIECE) * SAMPLE_PIECE).collect();
    picks.sort();
    picks.dedup();
    // nth used byte to its offset
    let ranges: Vec<(u64, u64)> = used.iter().collect();
    let mut out = Vec::new();
    let (mut ri, mut base) = (0, 0u64);
    for p in picks {
        while ri < ranges.len() && base + (ranges[ri].1 - ranges[ri].0) <= p {
            base += ranges[ri].1 - ranges[ri].0;
            ri += 1;
        }
        if ri == ranges.len() {
            break;
        }
        let at = ranges[ri].0 + (p - base);
        out.push((at, (at + SAMPLE_PIECE).min(ranges[ri].1)));
    }
    out
}

// what a stopped backup resumes from: the session (whose pins still hold its
// chunks) and each stream finished so far. The snapshot is taken again and
// dedup skips what is stored, so only the reading is repeated.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ResumeState {
    pub device: String,
    pub time: String,
    pub session: String,
    // (volume, stream) done, with the stream's chunks
    pub done_streams: Vec<(u32, u32, u64, Vec<ChunkRef>)>,
    // folder backups: root trees done, by root path
    pub done_roots: Vec<(Vec<u8>, Vec<ChunkRef>)>,
    pub read: u64,
    pub uploaded: u64,
}

const RESUME_MAGIC: &[u8] = b"commonty-backup-resume";

impl ResumeState {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.raw(RESUME_MAGIC).u16(1).str(&self.device).str(&self.time).str(&self.session);
        w.list(&self.done_streams, |w, (v, s, len, c)| {
            w.u32(*v).u32(*s).u64(*len);
            write_refs(w, c);
        });
        w.list(&self.done_roots, |w, (p, c)| {
            w.bytes(p);
            write_refs(w, c);
        });
        w.u64(self.read).u64(self.uploaded);
        w.buf
    }

    pub fn decode(b: &[u8]) -> Result<Self> {
        let mut r = Reader::new(b);
        r.magic(RESUME_MAGIC)?;
        if r.u16()? != 1 {
            return corrupt("resume state of an unknown version");
        }
        let s = ResumeState {
            device: r.str()?,
            time: r.str()?,
            session: r.str()?,
            done_streams: r.list(|r| Ok((r.u32()?, r.u32()?, r.u64()?, read_refs(r)?)))?,
            done_roots: r.list(|r| Ok((r.bytes()?, read_refs(r)?)))?,
            read: r.u64()?,
            uploaded: r.u64()?,
        };
        r.done()?;
        Ok(s)
    }

    // written whole or not at all: a temporary file, synced, renamed over
    pub fn save(&self, path: &std::path::Path) -> Result<()> {
        use std::io::Write;
        let tmp = path.with_extension("tmp");
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&self.encode())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)?;
        if let Some(dir) = path.parent() {
            if let Ok(d) = std::fs::File::open(dir) {
                let _ = d.sync_all();
            }
        }
        Ok(())
    }

    pub fn load(path: &std::path::Path) -> Result<Option<Self>> {
        match std::fs::read(path) {
            Ok(b) => Ok(Some(Self::decode(&b)?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn stream_done(&self, volume: u32, stream: u32) -> Option<&(u32, u32, u64, Vec<ChunkRef>)> {
        self.done_streams.iter().find(|(v, s, _, _)| *v == volume && *s == stream)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TimeShown {
    Estimating,
    Seconds(u64),
    Done,
}

// the larger of what is left to read at the reading speed and what is new to
// upload at the upload speed, each a moving average over the last minute;
// "Estimating" for the first minute; never a jump by more than half from one
// second to the next
pub struct TimeLeft {
    start: Option<f64>,
    samples: VecDeque<(f64, u64, u64)>,
    shown: Option<f64>,
}

const WINDOW: f64 = 60.0;

impl Default for TimeLeft {
    fn default() -> Self {
        Self::new()
    }
}

impl TimeLeft {
    pub fn new() -> Self {
        TimeLeft { start: None, samples: VecDeque::new(), shown: None }
    }

    // called once a second with the clock in seconds and the bars' counts
    pub fn update(&mut self, now: f64, read: u64, read_total: u64, uploaded: u64, upload_total: u64) -> TimeShown {
        if read >= read_total && uploaded >= upload_total {
            return TimeShown::Done;
        }
        let start = *self.start.get_or_insert(now);
        self.samples.push_back((now, read, uploaded));
        while self.samples.front().is_some_and(|s| now - s.0 > WINDOW) {
            self.samples.pop_front();
        }
        if now - start < WINDOW {
            return TimeShown::Estimating;
        }
        let &(t0, r0, u0) = self.samples.front().unwrap();
        let dt = (now - t0).max(1.0);
        let left = |done: u64, total: u64, then: u64| -> Option<f64> {
            let rest = total.saturating_sub(done) as f64;
            if rest == 0.0 {
                return Some(0.0);
            }
            let speed = done.saturating_sub(then) as f64 / dt;
            (speed > 0.0).then_some(rest / speed)
        };
        let raw = match (left(read, read_total, r0), left(uploaded, upload_total, u0)) {
            (Some(a), Some(b)) => a.max(b),
            // nothing moved in the last minute: keep what was shown
            _ => match self.shown {
                Some(s) => s,
                None => return TimeShown::Estimating,
            },
        };
        let next = match self.shown {
            Some(prev) => raw.clamp(prev * 0.5, prev * 1.5),
            None => raw,
        };
        self.shown = Some(next);
        TimeShown::Seconds(next.round() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_estimate_counts_spares_and_shortfall() {
        let e = estimate(&SizeInput { used: 200_000, excluded: 20_000, compression: 0.5, dedup: 0.0, k: 2, m: 1, allowance: 1_000_000, stored_now: 800_000 });
        assert_eq!(e.to_read, 180_000);
        assert_eq!(e.likely_stored, 90_000);
        assert_eq!(e.takes, 135_000);
        assert_eq!(e.left_after, 65_000);
        assert!(e.fits());
        let tight = estimate(&SizeInput { stored_now: 900_000, ..SizeInput { used: 200_000, excluded: 20_000, compression: 0.5, dedup: 0.0, k: 2, m: 1, allowance: 1_000_000, stored_now: 0 } });
        assert_eq!(tight.short, 35_000);
        assert!(!tight.fits());
    }

    #[test]
    fn compression_sample_keeps_incompressible_raw() {
        let text = b"the quick brown fox ".repeat(50_000);
        let mut noise = vec![0u8; 1 << 20];
        let mut x = 1u64;
        for b in noise.iter_mut() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = x as u8;
        }
        assert!(compression_ratio(&[&text]) < 0.05);
        assert_eq!(compression_ratio(&[&noise]), 1.0);
        let both = compression_ratio(&[&text, &noise]);
        assert!(both > 0.4 && both < 0.6, "{both}");
    }

    #[test]
    fn sample_is_spread_over_used_blocks() {
        let mut used = RangeSet::new();
        for i in 0..200u64 {
            used.insert(i * (10 << 20), i * (10 << 20) + (3 << 20));
        }
        let mut rng = crate::check::Rng::new(b"s");
        let r = sample_ranges(&used, &mut rng);
        assert!(r.len() > 40);
        for (a, b) in &r {
            assert!(used.contains_range(*a, *b));
        }
        assert!(r.iter().map(|(a, b)| b - a).sum::<u64>() <= SAMPLE_BYTES);
    }

    #[test]
    fn resume_state_round_trips_and_saves_whole() {
        let s = ResumeState {
            device: "pc".into(),
            time: "t".into(),
            session: "s1".into(),
            done_streams: vec![(0, 1, 77, vec![ChunkRef { id: [1; 32], len: 77 }])],
            done_roots: vec![(b"/home".to_vec(), vec![])],
            read: 5,
            uploaded: 3,
        };
        assert_eq!(ResumeState::decode(&s.encode()).unwrap(), s);
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("resume");
        assert_eq!(ResumeState::load(&p).unwrap(), None);
        s.save(&p).unwrap();
        assert_eq!(ResumeState::load(&p).unwrap(), Some(s.clone()));
        assert!(s.stream_done(0, 1).is_some() && s.stream_done(0, 0).is_none());
    }

    #[test]
    fn time_left_estimates_after_a_minute_and_never_jumps() {
        let mut t = TimeLeft::new();
        let total = 10_000_000u64;
        let mut read = 0u64;
        let mut up = 0u64;
        let mut prev: Option<u64> = None;
        for s in 0..400u64 {
            // reading at 20 kB/s, uploading at a speed that changes sharply
            read = (read + 20_000).min(total);
            up += if (100..160).contains(&s) { 1_000 } else { 30_000 };
            let shown = t.update(s as f64, read, total, up.min(total / 2), total / 2);
            if s < 60 {
                assert_eq!(shown, TimeShown::Estimating, "second {s}");
                continue;
            }
            if let TimeShown::Seconds(n) = shown {
                if let Some(p) = prev {
                    assert!(n as f64 <= p as f64 * 1.5 + 1.0 && n as f64 >= p as f64 * 0.5 - 1.0, "{p} -> {n} at {s}");
                }
                prev = Some(n);
            }
        }
        // the larger of the two: here reading is the slower
        let mut t = TimeLeft::new();
        for s in 0..=70u64 {
            let shown = t.update(s as f64, s * 1000, 1_000_000, s * 100_000, 50_000_000);
            if s == 70 {
                // read: 930000 left at 1000/s; upload: 43 MB left at 100 kB/s
                assert_eq!(shown, TimeShown::Seconds(930));
            }
        }
        assert_eq!(t.update(71.0, 1_000_000, 1_000_000, 50_000_000, 50_000_000), TimeShown::Done);
    }
}
