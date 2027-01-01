//! The box file AVIF and HEIC share (HEIF, ISO/IEC 23008-12; its boxes are
//! ISO/IEC 14496-12's): which pictures are in it, where their data is and what
//! is said of them. The pictures themselves are a decoder's.
//!
//! Threat: every length, count and place in it is the file's word. All are
//! checked against the file, and how many are read is bounded.
use std::collections::BTreeMap;

const MOST_ITEMS: usize = 4096;
const MOST_PARTS: usize = 65_536;
type Four = [u8; 4];

/// What is said of a picture
#[derive(Clone, Copy, Debug)]
pub(crate) enum Said<'a> {
    Size(u32, u32),
    /// Colours by H.273's numbers: primaries, curve, matrix, and whether black
    /// and white are at the ends
    Codes(u8, u8, u8, bool),
    Icc(&'a [u8]),
    /// Quarter turns against the clock
    Turned(u8),
    /// Mirrored: 0 top to bottom, 1 left to right
    Mirrored(u8),
    /// What an auxiliary picture is for
    Aux(&'a [u8]),
    /// The part of it that is the picture: width, height and where its middle
    /// is from the whole's, each over a number
    Part([u32; 8]),
    /// How a decoder is set: `av1C`, `hvcC`
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Decoder(&'a [u8]),
}

#[derive(Default)]
struct Item<'a> { kind: Four, parts: Vec<(u64, u64)>, inside: bool, said: Vec<Said<'a>> }

pub(crate) struct Heif<'a> {
    file: &'a [u8],
    // pictures kept in the head itself
    idat: &'a [u8],
    items: BTreeMap<u32, Item<'a>>,
    refs: Vec<(Four, u32, Vec<u32>)>,
    pub primary: u32,
}

// numbers off the front; a read past the end is None
#[derive(Clone, Copy)]
struct Cut<'a>(&'a [u8]);
impl<'a> Cut<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> { let (a, b) = self.0.split_at_checked(n)?; self.0 = b; Some(a) }
    fn n(&mut self, bytes: usize) -> Option<u64> { Some(self.take(bytes)?.iter().fold(0, |a, b| a << 8 | u64::from(*b))) }
    fn u8(&mut self) -> Option<u8> { Some(self.take(1)?[0]) }
    fn u16(&mut self) -> Option<u16> { Some(self.n(2)? as u16) }
    fn u32(&mut self) -> Option<u32> { Some(self.n(4)? as u32) }
    // an item's number: short in a box of the early versions
    fn id(&mut self, long: bool) -> Option<u32> { if long { self.u32() } else { Some(self.u16()?.into()) } }
    fn four(&mut self) -> Option<Four> { self.take(4)?.try_into().ok() }
    fn full(&mut self) -> Option<(u8, u32)> { let v = self.u32()?; Some(((v >> 24) as u8, v & 0xff_ffff)) }
    fn boxed(&mut self) -> Option<(Four, Cut<'a>)> {
        let whole = self.0.len() as u64;
        let (size, kind) = (u64::from(self.u32()?), self.four()?);
        let (size, head) = match size { 0 => (whole, 8), 1 => (self.n(8)?, 16), s => (s, 8) };
        Some((kind, Cut(self.take(usize::try_from(size.checked_sub(head)?).ok()?)?)))
    }
}

/// The boxes of a file's head, or None where it is no such file.
pub(crate) fn read(file: &[u8]) -> Option<Heif<'_>> {
    let mut all = Cut(file);
    let meta = loop {
        let (kind, b) = all.boxed()?;
        if &kind == b"meta" { break b; }
    };
    let mut meta = meta;
    meta.full()?;
    let mut out = Heif { file, idat: &[], items: BTreeMap::new(), refs: Vec::new(), primary: 0 };
    let (mut said, mut of, mut primary) = (Vec::new(), Vec::new(), None);
    while let Some((kind, mut b)) = meta.boxed() {
        match &kind {
            b"pitm" => { let (v, _) = b.full()?; primary = Some(b.id(v > 0)?); }
            b"idat" => out.idat = b.0,
            b"iinf" => {
                let (v, _) = b.full()?;
                b.id(v > 0)?;
                while let Some((_, mut e)) = b.boxed() {
                    let (v, _) = e.full()?;
                    if v < 2 { continue; }
                    let id = e.id(v > 2)?;
                    e.u16()?;
                    if out.items.len() >= MOST_ITEMS { return None; }
                    out.items.entry(id).or_default().kind = e.four()?;
                }
            }
            b"iloc" => places(&mut out, b)?,
            b"iref" => {
                let (v, _) = b.full()?;
                while let Some((kind, mut r)) = b.boxed() {
                    let (from, n) = (r.id(v > 0)?, r.u16()?);
                    if out.refs.len() >= MOST_ITEMS { return None; }
                    out.refs.push((kind, from, (0..n).map(|_| r.id(v > 0)).collect::<Option<_>>()?));
                }
            }
            b"iprp" => while let Some((kind, mut p)) = b.boxed() {
                if &kind == b"ipco" { while let Some((k, s)) = p.boxed() { if said.len() >= MOST_ITEMS { return None; } said.push(says(&k, s)); } }
                if &kind != b"ipma" { continue; }
                let (v, flags) = p.full()?;
                for _ in 0..p.u32()? {
                    let (id, n) = (p.id(v > 0)?, p.u8()?);
                    for _ in 0..n {
                        let which = if flags & 1 == 1 { p.u16()? & 0x7fff } else { u16::from(p.u8()? & 0x7f) };
                        if of.len() >= MOST_PARTS { return None; }
                        of.push((id, which));
                    }
                }
            },
            _ => {}
        }
    }
    for (id, which) in of {
        let (Some(i), Some(Some(s))) = (out.items.get_mut(&id), usize::from(which).checked_sub(1).and_then(|w| said.get(w))) else { continue };
        i.said.push(*s);
    }
    out.primary = primary?;
    out.items.contains_key(&out.primary).then_some(out)
}

fn places<'a>(out: &mut Heif<'a>, mut b: Cut<'a>) -> Option<()> {
    let (v, _) = b.full()?;
    let sizes = b.u16()?;
    let [offset, length, base, index] = [12, 8, 4, 0].map(|s| usize::from(sizes >> s & 15));
    if [offset, length, base, index].iter().any(|n| !matches!(n, 0 | 4 | 8)) { return None; }
    let mut parts = 0;
    for _ in 0..b.id(v > 1)? {
        let id = b.id(v > 1)?;
        let how = if v > 0 { b.u16()? & 15 } else { 0 };
        b.u16()?;
        let base = b.n(base)?;
        let n = b.u16()?;
        parts += usize::from(n);
        if parts > MOST_PARTS { return None; }
        let mut list = Vec::new();
        for _ in 0..n {
            if v > 0 { b.n(index)?; }
            list.push((base.checked_add(b.n(offset)?)?, b.n(length)?));
        }
        // data in another item or another file is not read
        if how > 1 { continue; }
        if out.items.len() >= MOST_ITEMS { return None; }
        let i = out.items.entry(id).or_default();
        (i.parts, i.inside) = (list, how == 1);
    }
    Some(())
}

fn says<'a>(kind: &Four, mut b: Cut<'a>) -> Option<Said<'a>> {
    Some(match kind {
        b"ispe" => { b.full()?; Said::Size(b.u32()?, b.u32()?) }
        b"colr" => match &b.four()? {
            b"nclx" => Said::Codes(b.u16()?.try_into().ok()?, b.u16()?.try_into().ok()?, b.u16()?.try_into().ok()?, b.u8()? >> 7 == 1),
            b"prof" | b"rICC" => Said::Icc(b.0),
            _ => return None,
        },
        b"irot" => Said::Turned(b.u8()? & 3),
        b"imir" => Said::Mirrored(b.u8()? & 1),
        b"auxC" => { b.full()?; Said::Aux(b.0.split(|c| *c == 0).next()?) }
        b"clap" => { let mut n = [0; 8]; for v in &mut n { *v = b.u32()?; } Said::Part(n) }
        b"av1C" | b"hvcC" => Said::Decoder(b.0),
        _ => return None,
    })
}

impl<'a> Heif<'a> {
    pub fn kind(&self, id: u32) -> Four { self.items.get(&id).map_or([0; 4], |i| i.kind) }
    pub fn said(&self, id: u32) -> &[Said<'a>] { self.items.get(&id).map_or(&[], |i| &i.said) }
    pub fn size(&self, id: u32) -> Option<(u32, u32)> { self.said(id).iter().find_map(|s| if let Said::Size(w, h) = s { Some((*w, *h)) } else { None }) }
    /// The pictures one is made of (`dimg`)
    pub fn made_of(&self, id: u32) -> &[u32] { self.refs.iter().find(|r| &r.0 == b"dimg" && r.1 == id).map_or(&[], |r| &r.2) }
    /// The picture that says more of this one, for what `of` says it is
    pub fn aux(&self, id: u32, of: &[u8]) -> Option<u32> {
        self.refs.iter().filter(|r| &r.0 == b"auxl" && r.2.contains(&id)).map(|r| r.1).find(|a| self.said(*a).iter().any(|s| matches!(s, Said::Aux(n) if *n == of)))
    }
    /// An item's bytes, its parts put together: never more than the file has
    pub fn data(&self, id: u32) -> Option<Vec<u8>> {
        let i = self.items.get(&id)?;
        let from = if i.inside { self.idat } else { self.file };
        let mut out = Vec::new();
        for (at, len) in &i.parts {
            let rest = from.get(usize::try_from(*at).ok()?..)?;
            // no length is all there is
            let part = if *len == 0 { rest } else { rest.get(..usize::try_from(*len).ok()?)? };
            if out.len() + part.len() > from.len() { return None; }
            out.extend_from_slice(part);
        }
        (!out.is_empty()).then_some(out)
    }
}

/// A picture made of tiles: how many across and down, and its size
pub(crate) fn grid(data: &[u8]) -> Option<(u32, u32, u32, u32)> {
    let mut b = Cut(data);
    b.u8()?;
    let wide = b.u8()? & 1 == 1;
    let (down, across) = (u32::from(b.u8()?) + 1, u32::from(b.u8()?) + 1);
    let mut n = || if wide { b.u32() } else { b.u16().map(u32::from) };
    Some((across, down, n()?, n()?))
}

impl Heif<'_> {
    /// Whether its see-through picture was worked into its colours already
    pub fn weakened(&self, id: u32) -> bool { self.refs.iter().any(|r| &r.0 == b"prem" && r.1 == id) }

    /// Its turn and then its mirror, as EXIF's orientation says both. What
    /// EXIF itself says does not count in such a file.
    pub fn turned(&self, id: u32) -> u16 {
        let (mut turn, mut mirror) = (0, None);
        for s in self.said(id) {
            match s { Said::Turned(n) => turn = *n, Said::Mirrored(m) => mirror = Some(*m), _ => {} }
        }
        match mirror {
            None => [1, 8, 3, 6][usize::from(turn & 3)],
            Some(1) => [2, 7, 4, 5][usize::from(turn & 3)],
            Some(_) => [4, 5, 2, 7][usize::from(turn & 3)],
        }
    }

    /// The part of it that is the picture, before its turn: left, top, width
    /// and height, of a whole that size. None is all of it.
    pub fn part(&self, id: u32, width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
        let n = self.said(id).iter().find_map(|s| if let Said::Part(n) = s { Some(*n) } else { None })?;
        let over = |v: f64, by: u32| (by > 0).then(|| v / f64::from(by));
        let (w, h) = (over(n[0].into(), n[1])?, over(n[2].into(), n[3])?);
        // where its middle is from the whole's
        let (x, y) = (over((n[4] as i32).into(), n[5])?, over((n[6] as i32).into(), n[7])?);
        let (left, top) = (x + (f64::from(width) - w) / 2.0, y + (f64::from(height) - h) / 2.0);
        let inside = left >= 0.0 && top >= 0.0 && w >= 1.0 && h >= 1.0 && left + w <= f64::from(width) && top + h <= f64::from(height);
        inside.then_some((left.round() as u32, top.round() as u32, w.round() as u32, h.round() as u32)).filter(|p| p.0 + p.2 <= width && p.1 + p.3 <= height)
    }
}
