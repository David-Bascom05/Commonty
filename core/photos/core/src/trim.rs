//! A video cut shorter without being made again (photos-editor.md): an MP4
//! or MOV whose picture and sound go over as they are, with an index of their
//! own. So it begins at a picture that stands by itself (a keyframe), and
//! nothing of what was cut before or after it is in the file but for what a
//! frame of sound reaches over. What a video holds beside picture and sound
//! (a phone's tracks of places and movements) stays behind.
//! A file is untrusted: counts and places are bounded, and nothing panics.

/// Reads `len` bytes of the file from a place in it.
pub type Read<'a> = dyn FnMut(u64, usize) -> Result<Vec<u8>, String> + 'a;

const MOST_INDEX: u64 = 256 << 20;
const MOST_BOXES: usize = 1 << 16;
const MOST_SAMPLES: usize = 2_000_000;
const MOST_TRACKS: usize = 16;
const CANNOT: &str = "this kind of video can't be trimmed";

fn no<T>() -> Result<T, String> { Err(CANNOT.into()) }
fn be32(b: &[u8], at: usize) -> Option<u32> { Some(u32::from_be_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?)) }
fn be64(b: &[u8], at: usize) -> Option<u64> { Some(u64::from_be_bytes(b.get(at..at.checked_add(8)?)?.try_into().ok()?)) }

// the boxes inside one, each with its name and what it holds
fn boxes(b: &[u8]) -> Option<Vec<([u8; 4], &[u8])>> {
    let (mut out, mut at) = (Vec::new(), 0usize);
    // (four zero bytes end a QuickTime list)
    while b.len().saturating_sub(at) >= 8 {
        if out.len() >= MOST_BOXES { return None; }
        let (head, len) = match be32(b, at)? { 0 => (8, b.len() - at), 1 => (16, usize::try_from(be64(b, at + 8)?).ok()?), n => (8, n as usize) };
        if len < head { return None; }
        let end = at.checked_add(len)?;
        out.push((b.get(at + 4..at + 8)?.try_into().ok()?, b.get(at + head..end)?));
        at = end;
    }
    Some(out)
}
fn child<'a>(b: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> { boxes(b)?.into_iter().find(|x| &x.0 == name).map(|x| x.1) }
fn boxed(name: &[u8; 4], body: &[u8]) -> Result<Vec<u8>, String> {
    let n = u32::try_from(body.len() + 8).map_err(|_| CANNOT)?;
    Ok([&n.to_be_bytes()[..], name, body].concat())
}

// one picture or frame of sound: where its bytes are, when it is decoded and
// shown (in the track's own time), how long it lasts
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sample { at: u64, size: u32, decoded: i64, shown: i64, lasts: u32, sync: bool, desc: u32 }

#[derive(Clone, Debug)]
struct Track {
    video: bool,
    // its boxes as they are but for the sample tables
    body: Vec<u8>,
    // its time's steps in a second
    scale: i64,
    // when it begins in the film, the first of its own time shown, and when
    // it ends, where its edit list says so (millionths of a second)
    empty: i64,
    first: i64,
    until: i64,
    samples: Vec<Sample>,
}

const SECOND: i64 = 1_000_000;
fn scaled(v: i64, to: i64, from: i64) -> i64 { i64::try_from(i128::from(v) * i128::from(to) / i128::from(from.max(1))).unwrap_or(i64::MAX) }

impl Track {
    // when a time of its own is in the film
    fn film(&self, t: i64) -> i64 { scaled(t - self.first, SECOND, self.scale).saturating_add(self.empty) }
    fn own(&self, film: i64) -> i64 { scaled(film - self.empty, self.scale, SECOND).saturating_add(self.first) }

    fn of(trak: &[u8], movie: i64, len: u64) -> Result<Option<Track>, String> {
        let mdia = child(trak, b"mdia").ok_or(CANNOT)?;
        let video = match child(mdia, b"hdlr").and_then(|h| h.get(8..12)) { Some(b"vide") => true, Some(b"soun") => false, _ => return Ok(None) };
        let mdhd = child(mdia, b"mdhd").ok_or(CANNOT)?;
        let scale = i64::from(be32(mdhd, if mdhd.first() == Some(&1) { 20 } else { 12 }).ok_or(CANNOT)?);
        if scale == 0 { return no(); }
        let table = child(mdia, b"minf").and_then(|m| child(m, b"stbl")).ok_or(CANNOT)?;
        let stsd = child(table, b"stsd").ok_or(CANNOT)?;
        // one that is locked says where its keys are in boxes this leaves out
        if boxes(stsd.get(8..).ok_or(CANNOT)?).ok_or(CANNOT)?.iter().any(|(k, _)| k.starts_with(b"enc") || k.starts_with(b"drm")) { return no(); }
        let (empty, first, until) = match child(trak, b"edts").and_then(|e| child(e, b"elst")) { Some(e) => edits(e, movie)?, None => (0, 0, i64::MAX) };
        Ok(Some(Track { video, body: trak.to_vec(), scale, empty, first, until, samples: samples(table, len).ok_or(CANNOT)? }))
    }
}

// an edit list with one part shown at its own speed, after nothing at most
fn edits(e: &[u8], movie: i64) -> Result<(i64, i64, i64), String> {
    let (mut empty, mut part) = (0i64, None);
    let (long, n) = (e.first() == Some(&1), be32(e, 4).ok_or(CANNOT)? as usize);
    if n > 16 { return no(); }
    for i in 0..n {
        let (lasts, from, rate) = if long { (be64(e, 8 + i * 20), be64(e, 16 + i * 20).map(|v| v as i64), be32(e, 24 + i * 20)) }
            else { (be32(e, 8 + i * 12).map(u64::from), be32(e, 12 + i * 12).map(|v| i64::from(v as i32)), be32(e, 16 + i * 12)) };
        let (Some(lasts), Some(from), Some(rate)) = (lasts.and_then(|l| i64::try_from(l).ok()), from, rate) else { return no() };
        if part.is_some() || rate != 0x0001_0000 || !(-1..=i64::MAX / 4).contains(&from) { return no(); }
        if from == -1 { empty = empty.saturating_add(lasts); } else { part = Some((from, lasts)); }
    }
    let Some((from, lasts)) = part else { return no() };
    let empty = scaled(empty, SECOND, movie);
    // (0: to its end, as some write it)
    Ok((empty, from, if lasts == 0 { i64::MAX } else { empty.saturating_add(scaled(lasts, SECOND, movie)) }))
}

fn samples(table: &[u8], len: u64) -> Option<Vec<Sample>> {
    let stsz = child(table, b"stsz")?;
    let (same, n) = (be32(stsz, 4)?, be32(stsz, 8)? as usize);
    if n == 0 || n > MOST_SAMPLES { return None; }
    let mut out = Vec::with_capacity(n.min(1 << 16));
    for i in 0..n { out.push(Sample { at: 0, size: if same > 0 { same } else { be32(stsz, 12 + i * 4)? }, decoded: 0, shown: 0, lasts: 0, sync: false, desc: 1 }); }
    // when each is decoded, and shown
    let pairs = |b: &[u8]| -> Option<Vec<(usize, u32)>> { (0..be32(b, 4)? as usize).take(MOST_SAMPLES + 1).map(|i| Some((be32(b, 8 + i * 8)? as usize, be32(b, 12 + i * 8)?))).collect() };
    let (mut at, mut time) = (0usize, 0i64);
    for (count, lasts) in pairs(child(table, b"stts")?)? {
        for s in out.iter_mut().skip(at).take(count) { (s.decoded, s.shown, s.lasts) = (time, time, lasts); time = time.checked_add(i64::from(lasts))?; }
        at = at.saturating_add(count);
    }
    if at < n { return None; }
    if let Some(c) = child(table, b"ctts") {
        let mut at = 0usize;
        for (count, by) in pairs(c)? {
            for s in out.iter_mut().skip(at).take(count) { s.shown += i64::from(by as i32); }
            at = at.saturating_add(count);
        }
    }
    match child(table, b"stss") {
        Some(b) => for i in 0..(be32(b, 4)? as usize).min(n) { out.get_mut((be32(b, 8 + i * 4)? as usize).checked_sub(1)?)?.sync = true; },
        None => for s in &mut out { s.sync = true; },
    }
    // where each is: chunks, and how many are in which
    let (chunks, wide) = match child(table, b"stco") { Some(b) => (b, false), None => (child(table, b"co64")?, true) };
    let many = be32(chunks, 4)? as usize;
    let stsc = child(table, b"stsc")?;
    let (mut i, mut row) = (0usize, 0usize);
    for c in 0..many {
        if i >= n { break; }
        while row + 1 < be32(stsc, 4)? as usize && be32(stsc, 8 + (row + 1) * 12)? as usize <= c + 1 { row += 1; }
        let (per, desc) = (be32(stsc, 12 + row * 12)? as usize, be32(stsc, 16 + row * 12)?);
        if per == 0 { return None; }
        let mut at = if wide { be64(chunks, 8 + c * 8)? } else { u64::from(be32(chunks, 8 + c * 4)?) };
        for s in out.iter_mut().skip(i).take(per) {
            (s.at, s.desc) = (at, desc);
            at = at.checked_add(u64::from(s.size)).filter(|e| *e <= len)?;
        }
        i = i.saturating_add(per);
    }
    (i >= n).then_some(out)
}

/// A video's own index, read to be cut by.
pub struct Film { kind: Vec<u8>, movie: Vec<u8>, scale: i64, tracks: Vec<Track>, picture: usize }

/// The cut video: `head`, and then these parts of the one it is cut from.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut { pub head: Vec<u8>, pub parts: Vec<(u64, u64)>, pub len: u64, pub from_ms: u64, pub to_ms: u64 }

impl Film {
    pub fn read(read: &mut Read, len: u64) -> Result<Film, String> {
        let (mut at, mut kind, mut movie) = (0u64, Vec::new(), None);
        for n in 0.. {
            if at >= len { break; }
            if n > MOST_BOXES { return no(); }
            let h = read(at, 16.min(len - at) as usize)?;
            let (head, size) = match be32(&h, 0).ok_or(CANNOT)? { 0 => (8, len - at), 1 => (16, be64(&h, 8).ok_or(CANNOT)?), n => (8, u64::from(n)) };
            if size < head || at.checked_add(size).is_none_or(|e| e > len) { return no(); }
            match h.get(4..8) {
                Some(b"ftyp") if size <= 4096 => kind = read(at, size as usize)?,
                Some(b"moov") => {
                    if movie.is_some() || size > MOST_INDEX { return no(); }
                    movie = Some(read(at + head, (size - head) as usize)?);
                }
                // in pieces, each with an index of its own
                Some(b"moof") => return no(),
                _ => {}
            }
            at += size;
        }
        let movie = movie.ok_or(CANNOT)?;
        let inside = boxes(&movie).ok_or(CANNOT)?;
        let mvhd = child(&movie, b"mvhd").ok_or(CANNOT)?;
        let scale = i64::from(be32(mvhd, if mvhd.first() == Some(&1) { 20 } else { 12 }).ok_or(CANNOT)?);
        if scale == 0 || inside.iter().any(|(k, _)| k == b"mvex") { return no(); }
        let mut tracks = Vec::new();
        for (_, t) in inside.iter().filter(|(k, _)| k == b"trak").take(MOST_TRACKS) { if let Some(t) = Track::of(t, scale, len)? { tracks.push(t); } }
        let picture = tracks.iter().position(|t| t.video).ok_or(CANNOT)?;
        // (a cover picture is a track of its own in some)
        let mut n = 0;
        tracks.retain(|t| { n += 1; !t.video || n - 1 == picture });
        let picture = tracks.iter().position(|t| t.video).ok_or(CANNOT)?;
        Ok(Film { kind, movie, scale, tracks, picture })
    }

    /// What a player shows: each picture and sound as it is stored, and when,
    /// in milliseconds; the tracks one after the other, as they are decoded.
    pub fn shown(&self, read: &mut Read) -> Result<Vec<(Vec<u8>, i64)>, String> {
        let mut out = Vec::new();
        for t in &self.tracks {
            for s in &t.samples {
                let at = t.film(s.shown);
                if t.film(s.shown + i64::from(s.lasts)) > t.empty && at < t.until { out.push((read(s.at, s.size as usize)?, at.div_euclid(1000))); }
            }
        }
        Ok(out)
    }

    // the samples it can begin at, and when: its keyframes, from the last that
    // is shown by the time the film begins
    fn firsts(&self) -> Vec<(usize, i64)> {
        let t = &self.tracks[self.picture];
        let mut out: Vec<(usize, i64)> = Vec::new();
        for (i, s) in t.samples.iter().enumerate().filter(|(_, s)| s.sync && t.film(s.shown) < t.until) {
            if s.shown <= t.first { out.clear(); }
            out.push((i, t.film(s.shown).max(0)));
        }
        out
    }

    /// Where a cut can begin, in milliseconds from the film's start.
    pub fn starts(&self) -> Vec<u64> {
        let mut out: Vec<u64> = self.firsts().iter().map(|(_, at)| ms(*at)).collect();
        out.dedup();
        out
    }

    fn end(&self) -> i64 { let t = &self.tracks[self.picture]; t.samples.iter().map(|s| t.film(s.shown + i64::from(s.lasts))).max().unwrap_or(0).min(t.until) }
    pub fn duration_ms(&self) -> u64 { ms(self.end()) }

    /// Cut from the last place it can begin at or before `from_ms`, to the
    /// first picture at or after `to_ms`; `from_ms` and `to_ms` of the answer
    /// say which those were.
    pub fn cut(&self, from_ms: u64, to_ms: u64) -> Result<Cut, String> {
        let want = |ms: u64| i64::try_from(ms).unwrap_or(i64::MAX / 2000).saturating_mul(1000);
        let t = &self.tracks[self.picture];
        // (a millisecond is not exact: one that `starts` named is that one)
        let firsts = self.firsts();
        let &(a, from) = firsts.iter().rev().find(|(_, at)| ms(*at) <= from_ms).or(firsts.first()).ok_or(CANNOT)?;
        if to_ms <= ms(from) || to_ms <= from_ms { return Err("nothing would be left of it".into()); }
        let to = want(to_ms).min(self.end());
        // up to where everything shown by then is in, and nothing later
        let mut b = t.samples.iter().rposition(|s| t.film(s.shown) < to).unwrap_or(a).max(a) + 1;
        let mut after = vec![i64::MAX; t.samples.len() + 1];
        for i in (a..t.samples.len()).rev() { after[i] = after[i + 1].min(t.samples[i].shown); }
        let mut most = t.samples[a..b].iter().map(|s| s.shown).max().unwrap_or(0);
        while b < t.samples.len() && most > after[b] { most = most.max(t.samples[b].shown); b += 1; }
        let to = if b < t.samples.len() { t.film(after[b]) } else { self.end() }.min(t.until);
        if to <= from { return Err("nothing would be left of it".into()); }

        let mut kept: Vec<(usize, Vec<usize>)> = Vec::new();
        for (n, x) in self.tracks.iter().enumerate() {
            // (what comes after its first and is shown before it leans on what
            // is not there; nothing later leans on that)
            if n == self.picture { kept.push((n, (a..b).filter(|i| x.samples[*i].shown >= x.samples[a].shown).collect())); continue; }
            let Some(last) = x.samples.iter().rposition(|s| x.film(s.shown) < to.min(x.until)) else { continue };
            let mut first = x.samples.iter().position(|s| x.film(s.shown + i64::from(s.lasts)) > from).unwrap_or(last + 1);
            while first > 0 && first <= last && !x.samples[first].sync { first -= 1; }
            if first <= last { kept.push((n, (first..=last).collect())); }
        }
        self.written(&kept, from, to)
    }

    fn written(&self, kept: &[(usize, Vec<usize>)], from: i64, to: i64) -> Result<Cut, String> {
        // every sample kept, in the order the file has them, as runs of one
        // track's that lie side by side: its chunks
        let mut all: Vec<(u64, usize, usize)> = kept.iter().enumerate().flat_map(|(k, (n, own))| own.iter().enumerate().map(move |(nth, i)| (self.tracks[*n].samples[*i].at, k, nth))).collect();
        all.sort_unstable();
        struct Chunk { track: usize, first: usize, many: u32, at: u64, from: u64, size: u64, desc: u32 }
        let (mut chunks, mut size): (Vec<Chunk>, u64) = (Vec::new(), 0);
        for (at, k, i) in all {
            let s = self.tracks[kept[k].0].samples[kept[k].1[i]];
            match chunks.last_mut() {
                Some(c) if c.track == k && c.first + c.many as usize == i && c.from + c.size == at && c.desc == s.desc => { c.many += 1; c.size += u64::from(s.size); }
                _ => chunks.push(Chunk { track: k, first: i, many: 1, at: size, from: at, size: u64::from(s.size), desc: s.desc }),
            }
            size += u64::from(s.size);
        }
        let wide = size > u64::from(u32::MAX) - (MOST_INDEX + 8192);
        // the chunks' places are after an index whose size they don't change
        let index = |start: u64| -> Result<Vec<u8>, String> {
            let (mut body, lasts) = (Vec::new(), scaled(to - from, self.scale, SECOND));
            let mut n = 0;
            for (name, b) in boxes(&self.movie).ok_or(CANNOT)? {
                match &name {
                    b"mvhd" => body.extend(boxed(&name, &with_duration(b, (12, 20), lasts)?)?),
                    b"trak" => if let Some(k) = kept.iter().position(|(t, _)| self.tracks[*t].body == b).filter(|k| *k >= n) {
                        n = k + 1;
                        let mine: Vec<(u64, u32, u32)> = chunks.iter().filter(|c| c.track == k).map(|c| (c.at + start, c.many, c.desc)).collect();
                        // in the order they are played
                        let ordered = { let mut f: Vec<usize> = chunks.iter().filter(|c| c.track == k).map(|c| c.first).collect(); let was = f.clone(); f.sort_unstable(); f == was };
                        if !ordered { return no(); }
                        body.extend(self.track(&kept[k], from, to, &mine, wide)?);
                    },
                    b"iods" => {}
                    _ => body.extend(boxed(&name, b)?),
                }
            }
            boxed(b"moov", &body)
        };
        let before = self.kind.len() as u64 + index(0)?.len() as u64 + if wide { 16 } else { 8 };
        let mut head = [&self.kind[..], &index(before)?].concat();
        if wide { head.extend([&1u32.to_be_bytes()[..], b"mdat", &(size + 16).to_be_bytes()].concat()); } else { head.extend([&(size as u32 + 8).to_be_bytes()[..], b"mdat"].concat()); }
        let mut parts: Vec<(u64, u64)> = Vec::new();
        for c in &chunks { match parts.last_mut() { Some(p) if p.0 + p.1 == c.from => p.1 += c.size, _ => parts.push((c.from, c.size)) } }
        Ok(Cut { len: head.len() as u64 + size, head, parts, from_ms: ms(from), to_ms: ms(to) })
    }

    fn track(&self, (n, own): &(usize, Vec<usize>), from: i64, to: i64, chunks: &[(u64, u32, u32)], wide: bool) -> Result<Vec<u8>, String> {
        let t = &self.tracks[*n];
        let mut s: Vec<Sample> = own.iter().map(|i| t.samples[*i]).collect();
        // one lasts until the next that is there is decoded
        for i in 1..s.len() { s[i - 1].lasts = u32::try_from(s[i].decoded - s[i - 1].decoded).map_err(|_| CANNOT)?; }
        let zero = s[0].decoded;
        let long: i64 = s.iter().map(|s| i64::from(s.lasts)).sum();
        // nothing, where its first is shown later than the film begins; then
        // from there, or from the middle of a frame of sound
        let begins = s.iter().map(|s| s.shown).min().unwrap_or(0).max(t.own(from)).max(t.first);
        let gap = scaled((t.film(begins) - from).max(0), self.scale, SECOND);
        let ends = own.iter().map(|i| t.film(t.samples[*i].shown + i64::from(t.samples[*i].lasts))).max().unwrap_or(0).min(to).min(t.until);
        let lasts = scaled((ends - t.film(begins)).max(0), self.scale, SECOND);
        let mut list: Vec<(i64, i64)> = Vec::new();
        if gap > 0 { list.push((gap, -1)); }
        list.push((lasts, begins - zero));
        let elst = [&[1, 0, 0, 0][..], &(list.len() as u32).to_be_bytes(), &list.iter().flat_map(|(l, f)| [&l.to_be_bytes()[..], &f.to_be_bytes(), &[0, 1, 0, 0]].concat()).collect::<Vec<u8>>()].concat();
        let edts = boxed(b"edts", &boxed(b"elst", &elst)?)?;

        let mut body = Vec::new();
        for (name, x) in boxes(&t.body).ok_or(CANNOT)? {
            match &name {
                b"tkhd" => { body.extend(boxed(&name, &with_duration(x, (16, 24), gap + lasts)?)?); body.extend(&edts); }
                b"mdia" => {
                    let mut mdia = Vec::new();
                    for (name, x) in boxes(x).ok_or(CANNOT)? {
                        match &name {
                            b"mdhd" => mdia.extend(boxed(&name, &with_duration(x, (12, 20), long)?)?),
                            b"minf" => {
                                let mut minf = Vec::new();
                                for (name, x) in boxes(x).ok_or(CANNOT)? {
                                    if &name == b"stbl" { minf.extend(boxed(&name, &table(child(x, b"stsd").ok_or(CANNOT)?, &s, chunks, wide)?)?); } else { minf.extend(boxed(&name, x)?); }
                                }
                                mdia.extend(boxed(&name, &minf)?);
                            }
                            _ => mdia.extend(boxed(&name, x)?),
                        }
                    }
                    body.extend(boxed(&name, &mdia)?);
                }
                // what it says of the old times, and of tracks that stay behind
                b"edts" | b"tref" => {}
                _ => body.extend(boxed(&name, x)?),
            }
        }
        boxed(b"trak", &body)
    }
}

fn ms(us: i64) -> u64 { u64::try_from(us.saturating_add(500) / 1000).unwrap_or(0) }

// a header with its duration, which is at `at.0` or, in its long form, `at.1`
// after its time's steps (or, in a track's, after its number)
fn with_duration(b: &[u8], at: (usize, usize), d: i64) -> Result<Vec<u8>, String> {
    let mut out = b.to_vec();
    let long = b.first() == Some(&1);
    let at = if long { at.1 } else { at.0 } + 4;
    let bytes = if long { d.to_be_bytes().to_vec() } else { u32::try_from(d).map_err(|_| CANNOT)?.to_be_bytes().to_vec() };
    out.get_mut(at..at + bytes.len()).ok_or(CANNOT)?.copy_from_slice(&bytes);
    Ok(out)
}

fn table(stsd: &[u8], s: &[Sample], chunks: &[(u64, u32, u32)], wide: bool) -> Result<Vec<u8>, String> {
    // equal ones in a row are said once
    fn runs(all: impl Iterator<Item = u32>) -> Vec<(u32, u32)> {
        let mut out: Vec<(u32, u32)> = Vec::new();
        for v in all { match out.last_mut() { Some(r) if r.1 == v => r.0 += 1, _ => out.push((1, v)) } }
        out
    }
    let listed = |version: u8, n: usize, rows: Vec<u8>| -> Vec<u8> { [&[version, 0, 0, 0][..], &(n as u32).to_be_bytes(), &rows].concat() };
    let pairs = |r: &[(u32, u32)]| -> Vec<u8> { r.iter().flat_map(|(a, b)| [a.to_be_bytes(), b.to_be_bytes()].concat()).collect() };
    let mut out = boxed(b"stsd", stsd)?;
    let times = runs(s.iter().map(|s| s.lasts));
    out.extend(boxed(b"stts", &listed(0, times.len(), pairs(&times)))?);
    if s.iter().any(|s| s.shown != s.decoded) {
        let later = runs(s.iter().map(|s| (s.shown - s.decoded) as i32 as u32));
        out.extend(boxed(b"ctts", &listed(u8::from(s.iter().any(|s| s.shown < s.decoded)), later.len(), pairs(&later)))?);
    }
    if s.iter().any(|s| !s.sync) {
        let sync: Vec<u32> = s.iter().enumerate().filter(|(_, s)| s.sync).map(|(i, _)| i as u32 + 1).collect();
        out.extend(boxed(b"stss", &listed(0, sync.len(), sync.iter().flat_map(|n| n.to_be_bytes()).collect()))?);
    }
    let sizes: Vec<u8> = s.iter().flat_map(|s| s.size.to_be_bytes()).collect();
    out.extend(boxed(b"stsz", &[&[0; 8][..], &(s.len() as u32).to_be_bytes(), &sizes].concat())?);
    let mut rows: Vec<(u32, u32, u32)> = Vec::new();
    for (i, (_, many, desc)) in chunks.iter().enumerate() { if rows.last().is_none_or(|r| (r.1, r.2) != (*many, *desc)) { rows.push((i as u32 + 1, *many, *desc)); } }
    out.extend(boxed(b"stsc", &listed(0, rows.len(), rows.iter().flat_map(|r| [r.0.to_be_bytes(), r.1.to_be_bytes(), r.2.to_be_bytes()].concat()).collect()))?);
    let places: Vec<u8> = if wide { chunks.iter().flat_map(|c| c.0.to_be_bytes()).collect() } else { chunks.iter().flat_map(|c| (c.0 as u32).to_be_bytes()).collect() };
    out.extend(boxed(if wide { b"co64" } else { b"stco" }, &listed(0, chunks.len(), places))?);
    Ok(out)
}
