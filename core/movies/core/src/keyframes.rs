//! Where a film's keyframes are, read from its own index (movies.md,
//! Casting): a TV is given a film in pieces that each begin at one, so its
//! picture can go to it as it is. Matroska's Cues, MP4's sample tables. A
//! file is untrusted: sizes and counts are bounded and nothing here panics.
use crate::probe::{be32, be64, boxes, child, ebml_id, ebml_size, elements, moov, path, uint, At, MOST_INDEX};

/// The most keyframes read: a day of film at two a second.
const MOST: usize = 200_000;
/// The most of a Matroska file's head looked through for where its index is.
const HEAD: u64 = 1 << 20;

/// The times of the first video track's keyframes, in milliseconds, rising;
/// None when the file has no index this reads.
pub fn keyframes(container: &str, f: &dyn At) -> Option<Vec<u64>> {
    let mut at = match container.to_ascii_lowercase().as_str() {
        "mp4" | "m4v" | "mov" => mp4(f)?,
        "mkv" | "webm" => mkv(f)?,
        _ => return None,
    };
    at.sort_unstable();
    at.dedup();
    (!at.is_empty()).then_some(at)
}

const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114D_9B74;
const INFO: u32 = 0x1549_A966;
const TRACKS: u32 = 0x1654_AE6B;
const CUES: u32 = 0x1C53_BB6B;
const CLUSTER: u32 = 0x1F43_B675;

fn mkv(f: &dyn At) -> Option<Vec<u64>> {
    let head = f.read_at(0, f.size().min(HEAD) as usize)?;
    let (id, a) = ebml_id(&head, 0)?;
    if id != 0x1A45_DFA3 { return None; }
    let (size, body) = ebml_size(&head, a)?;
    let seg = usize::try_from(size?).ok().and_then(|s| body.checked_add(s))?;
    let (id, a) = ebml_id(&head, seg)?;
    if id != SEGMENT { return None; }
    let start = ebml_size(&head, a)?.1;
    let (mut scale, mut track, mut cues) = (1_000_000u64, None, None);
    let mut at = start;
    while at < head.len() {
        let Some((id, a)) = ebml_id(&head, at) else { break };
        let Some((size, body)) = ebml_size(&head, a) else { break };
        if id == CLUSTER { break; }
        let Some(end) = size.and_then(|s| usize::try_from(s).ok()).and_then(|s| body.checked_add(s)) else { break };
        let b = head.get(body..end.min(head.len())).unwrap_or_default();
        match id {
            SEEK_HEAD => for (k, seek) in elements(b) {
                if k != 0x4DBB { continue; }
                let inner = elements(seek);
                let of = |want: u32| inner.iter().find(|e| e.0 == want).map(|e| uint(e.1));
                if of(0x53AB) == Some(u64::from(CUES)) { cues = of(0x53AC).and_then(|p| p.checked_add(start as u64)); }
            },
            INFO => for (k, v) in elements(b) { if k == 0x2A_D7B1 { scale = uint(v).max(1); } },
            TRACKS => for (k, t) in elements(b) {
                if k != 0xAE || track.is_some() { continue; }
                let inner = elements(t);
                let of = |want: u32| inner.iter().find(|e| e.0 == want).map(|e| uint(e.1));
                if of(0x83) == Some(1) { track = of(0xD7); }
            },
            CUES => cues = Some(at as u64),
            _ => {}
        }
        at = end;
    }
    let (track, cues) = (track?, cues?);
    let h = f.read_at(cues, 12)?;
    let (id, a) = ebml_id(&h, 0)?;
    if id != CUES { return None; }
    let (size, body) = ebml_size(&h, a)?;
    let size = size.filter(|s| *s <= MOST_INDEX)?;
    let b = f.read_at(cues.checked_add(body as u64)?, usize::try_from(size).ok()?)?;
    if b.len() as u64 != size { return None; }
    let mut out = Vec::new();
    let mut at = 0;
    while at < b.len() && out.len() < MOST {
        let (id, a) = ebml_id(&b, at)?;
        let (size, body) = ebml_size(&b, a)?;
        let end = usize::try_from(size?).ok().and_then(|s| body.checked_add(s)).filter(|e| *e <= b.len())?;
        if id == 0xBB {
            let point = elements(&b[body..end]);
            let ours = point.iter().any(|(k, v)| *k == 0xB7 && elements(v).iter().any(|(k, v)| *k == 0xF7 && uint(v) == track));
            if let (true, Some(t)) = (ours, point.iter().find(|e| e.0 == 0xB3)) {
                out.push((u128::from(uint(t.1)) * u128::from(scale) / 1_000_000).min(u128::from(u64::MAX)) as u64);
            }
        }
        at = end;
    }
    Some(out)
}

fn mp4(f: &dyn At) -> Option<Vec<u64>> {
    let m = moov(f)?;
    let trak = boxes(&m).into_iter().find(|(k, t)| k == b"trak" && path(t, &[b"mdia", b"hdlr"]).and_then(|h| h.get(8..12)) == Some(b"vide"))?.1;
    let mdhd = path(trak, &[b"mdia", b"mdhd"])?;
    let scale = i128::from(be32(mdhd, if mdhd.first() == Some(&1) { 20 } else { 12 })?);
    if scale == 0 { return None; }
    let table = path(trak, &[b"mdia", b"minf", b"stbl"])?;
    // the edit list's first real edit: the media time shown at the film's 0
    let shift = path(trak, &[b"edts", b"elst"]).and_then(|e| {
        let long = e.first() == Some(&1);
        (0..be32(e, 4)?.min(16) as usize).find_map(|i| {
            let t = if long { be64(e, 8 + i * 20 + 8)? as i64 } else { i64::from(be32(e, 8 + i * 12 + 4)? as i32) };
            (t >= 0).then_some(i128::from(t))
        })
    }).unwrap_or(0);
    let pairs = |b: &'_ [u8]| -> Vec<(u64, u32)> { b.get(8..).unwrap_or_default().chunks_exact(8).filter_map(|c| Some((u64::from(be32(c, 0)?), be32(c, 4)?))).collect() };
    let (times, offsets) = (pairs(child(table, b"stts")?), child(table, b"ctts").map(pairs).unwrap_or_default());
    let (mut ti, mut first, mut time) = (0usize, 0u64, 0i128);
    let (mut oi, mut ofirst) = (0usize, 0u64);
    let mut out = Vec::new();
    // samples are named from 1, rising; one out of order ends the reading
    let mut last = 0u64;
    for c in child(table, b"stss")?.get(8..)?.chunks_exact(4).take(MOST) {
        let n = u64::from(be32(c, 0)?);
        if n <= last { return None; }
        last = n;
        let n = n - 1;
        while let Some((count, delta)) = times.get(ti).filter(|(count, _)| first + count <= n) {
            time += i128::from(*count) * i128::from(*delta);
            first += count;
            ti += 1;
        }
        let decoded = time + i128::from(n - first) * i128::from(times.get(ti)?.1);
        while let Some((count, _)) = offsets.get(oi).filter(|(count, _)| ofirst + count <= n) { ofirst += count; oi += 1; }
        let shown = decoded + offsets.get(oi).map_or(0, |o| i128::from(o.1 as i32)) - shift;
        out.push(u64::try_from(shown.max(0) * 1000 / scale).ok()?);
    }
    Some(out)
}
