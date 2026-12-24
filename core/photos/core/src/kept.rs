//! How an original is kept (photos.md, What is kept): as it came, or made
//! smaller without loss by a codec that rebuilds it byte for byte. Keeping
//! proves the rebuild before it trusts the smaller form, and reading proves
//! it again against the original's hash.

const MAGIC: &[u8; 4] = b"CPK1";
/// The kept form's header: magic, codec, original length, hash.
pub const HEAD: usize = 4 + 1 + 8 + 32;

/// What a file is, from its first bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Jpeg,
    Png,
    Heic,
    Webp,
    Gif,
    // camera raw in a TIFF container (DNG, CR2, NEF, ARW, PEF, ORF, RW2)
    RawTiff,
    // Canon's ISO-BMFF raw, and Fujifilm's
    Cr3,
    Raf,
    Video,
    Other,
}

pub fn sniff(b: &[u8]) -> Kind {
    let at = |i: usize, s: &[u8]| b.get(i..i + s.len()) == Some(s);
    if at(0, &[0xff, 0xd8, 0xff]) { return Kind::Jpeg; }
    if at(0, b"\x89PNG\r\n\x1a\n") { return Kind::Png; }
    if at(0, b"GIF87a") || at(0, b"GIF89a") { return Kind::Gif; }
    if at(0, b"RIFF") && at(8, b"WEBP") { return Kind::Webp; }
    match crate::raw::form(b) {
        Some(crate::raw::Form::Tiff { .. }) => return Kind::RawTiff,
        Some(crate::raw::Form::Cr3) => return Kind::Cr3,
        Some(crate::raw::Form::Raf) => return Kind::Raf,
        None => {}
    }
    if at(4, b"ftyp") {
        let brand = b.get(8..12).unwrap_or_default();
        return match brand {
            b"heic" | b"heix" | b"mif1" | b"msf1" | b"heim" | b"heis" | b"avif" => Kind::Heic,
            _ => Kind::Video,
        };
    }
    if at(0, &[0x1a, 0x45, 0xdf, 0xa3]) || (at(0, b"RIFF") && at(8, b"AVI ")) { return Kind::Video; }
    Kind::Other
}

/// A lossless codec for one kind of file. `shrink` may decline (None).
pub trait Codec: Send + Sync {
    fn id(&self) -> u8;
    fn kind(&self) -> Kind;
    fn shrink(&self, original: &[u8]) -> Option<Vec<u8>>;
    fn restore(&self, shrunk: &[u8]) -> Result<Vec<u8>, String>;
}

pub const STORED: u8 = 0;

/// The kept form of `original`: the smallest a codec for its kind makes
/// whose rebuild is the original byte for byte, else the original itself.
pub fn keep(original: &[u8], codecs: &[&dyn Codec]) -> Vec<u8> {
    let kind = sniff(original);
    let hash = *blake3::hash(original).as_bytes();
    let mut best: Option<(u8, Vec<u8>)> = None;
    for c in codecs.iter().filter(|c| c.kind() == kind && c.id() != STORED) {
        let Some(small) = c.shrink(original) else { continue };
        if small.len() >= best.as_ref().map_or(original.len(), |(_, b)| b.len()) { continue; }
        // trust nothing the rebuild does not give back exactly
        if c.restore(&small).is_ok_and(|back| back == original) { best = Some((c.id(), small)); }
    }
    let (id, body) = best.unwrap_or((STORED, original.to_vec()));
    let mut out = Vec::with_capacity(HEAD + body.len());
    out.extend_from_slice(MAGIC);
    out.push(id);
    out.extend_from_slice(&(original.len() as u64).to_be_bytes());
    out.extend_from_slice(&hash);
    out.extend_from_slice(&body);
    out
}

/// A video kept streamable (mp4.rs): its index first, when that rebuilds the
/// original byte for byte; else as it came. Not smaller, but faster to play.
pub fn keep_streamable(original: &[u8], codec: &dyn Codec) -> Vec<u8> {
    let hash = *blake3::hash(original).as_bytes();
    let (id, body) = match codec.shrink(original) {
        Some(s) if codec.restore(&s).is_ok_and(|back| back == original) => (codec.id(), s),
        _ => (STORED, original.to_vec()),
    };
    let mut out = Vec::with_capacity(HEAD + body.len());
    out.extend_from_slice(MAGIC);
    out.push(id);
    out.extend_from_slice(&(original.len() as u64).to_be_bytes());
    out.extend_from_slice(&hash);
    out.extend_from_slice(&body);
    out
}

/// The kept form's header for an original kept as it came, written before
/// its bytes when it is too large to hold whole.
pub fn stored_head(len: u64, hash: &[u8; 32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEAD);
    out.extend_from_slice(MAGIC);
    out.push(STORED);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(hash);
    out
}

/// The same for a kept form a codec made while the original was streamed
/// (`mp4::streamed`): its body follows.
pub fn streamed_head(codec: u8, len: u64, hash: &[u8; 32]) -> Vec<u8> {
    let mut out = stored_head(len, hash);
    out[4] = codec;
    out
}

/// The codec a kept form uses, and the original's length.
pub fn head(kept: &[u8]) -> Result<(u8, u64), String> {
    if kept.len() < HEAD || &kept[..4] != MAGIC { return Err("not a kept photo".into()); }
    let len = u64::from_be_bytes(kept[5..13].try_into().map_err(|_| "short")?);
    Ok((kept[4], len))
}

/// The original, byte for byte, or an error: never a near copy.
pub fn restore(kept: &[u8], codecs: &[&dyn Codec]) -> Result<Vec<u8>, String> {
    let (id, len) = head(kept)?;
    let body = &kept[HEAD..];
    let original = if id == STORED {
        body.to_vec()
    } else {
        codecs.iter().find(|c| c.id() == id).ok_or("this device cannot open that kept form yet")?.restore(body)?
    };
    if original.len() as u64 != len || blake3::hash(&original).as_bytes() != &kept[13..45] {
        return Err("the kept photo does not rebuild its original".into());
    }
    Ok(original)
}

/// What reads a kept form by range: from a place in it, so much of it, less
/// only at its end.
pub type Range<'a> = &'a mut dyn FnMut(u64, u64) -> Result<Vec<u8>, String>;

// read at a time when an original is rebuilt in parts
const PART: u64 = 4 << 20;

/// The original written to `out`, byte for byte, read in parts where its
/// form allows (a long video is never held whole), or an error: `out` then
/// holds nothing to keep.
pub fn restore_to(read: Range, codecs: &[&dyn Codec], out: &mut dyn std::io::Write) -> Result<(), String> {
    let top = read(0, HEAD as u64)?;
    let (id, len) = head(&top)?;
    let mut to = Hashed { out, hash: blake3::Hasher::new(), len: 0 };
    if id == STORED {
        to.copy(read, HEAD as u64, len)?;
    } else if id == crate::mp4::ID {
        crate::mp4::restore_parts(&mut |at, n| read(HEAD as u64 + at, n), len, &mut to)?;
    } else {
        // a codec that works on the whole
        let mut kept = top.clone();
        loop {
            let part = read(kept.len() as u64, PART)?;
            kept.extend_from_slice(&part);
            if (part.len() as u64) < PART { break; }
        }
        to.put(&restore(&kept, codecs)?)?;
    }
    if to.len != len || to.hash.finalize().as_bytes() != &top[13..45] {
        return Err("the kept photo does not rebuild its original".into());
    }
    Ok(())
}

/// Where a rebuilt original goes, hashed on its way.
pub struct Hashed<'a> { out: &'a mut dyn std::io::Write, hash: blake3::Hasher, len: u64 }

impl Hashed<'_> {
    pub fn put(&mut self, b: &[u8]) -> Result<(), String> {
        self.hash.update(b);
        self.len += b.len() as u64;
        self.out.write_all(b).map_err(|e| e.to_string())
    }
    /// `len` bytes from `at`, all of them or an error.
    pub fn copy(&mut self, read: Range, at: u64, len: u64) -> Result<(), String> {
        let mut done = 0;
        while done < len {
            let b = read(at + done, PART.min(len - done))?;
            if b.is_empty() { return Err("the kept photo is cut short".into()); }
            done += b.len() as u64;
            self.put(&b)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // a toy codec: drops a run of zeros it puts back
    struct Zeros;
    impl Codec for Zeros {
        fn id(&self) -> u8 { 9 }
        fn kind(&self) -> Kind { Kind::Png }
        fn shrink(&self, o: &[u8]) -> Option<Vec<u8>> {
            let n = o.iter().rev().take_while(|b| **b == 0).count();
            (n > 0).then(|| { let mut v = o[..o.len() - n].to_vec(); v.extend_from_slice(&(n as u32).to_be_bytes()); v })
        }
        fn restore(&self, s: &[u8]) -> Result<Vec<u8>, String> {
            let (body, n) = s.split_at(s.len().checked_sub(4).ok_or("short")?);
            let mut v = body.to_vec();
            v.resize(v.len() + u32::from_be_bytes(n.try_into().unwrap()) as usize, 0);
            Ok(v)
        }
    }
    // a codec that lies: its rebuild is not the original
    struct Liar;
    impl Codec for Liar {
        fn id(&self) -> u8 { 8 }
        fn kind(&self) -> Kind { Kind::Png }
        fn shrink(&self, _: &[u8]) -> Option<Vec<u8>> { Some(vec![1]) }
        fn restore(&self, _: &[u8]) -> Result<Vec<u8>, String> { Ok(vec![1, 2]) }
    }

    fn png(tail: usize) -> Vec<u8> {
        let mut v = b"\x89PNG\r\n\x1a\nIHDR....".to_vec();
        v.resize(v.len() + tail, 0);
        v
    }

    #[test]
    fn a_smaller_form_is_kept_only_when_it_rebuilds_exactly() {
        let original = png(1000);
        let kept = keep(&original, &[&Liar, &Zeros]);
        assert_eq!(head(&kept).unwrap(), (9, original.len() as u64));
        assert!(kept.len() < original.len());
        assert_eq!(restore(&kept, &[&Zeros]).unwrap(), original);
        // with only the liar, it is kept as it came
        let kept = keep(&original, &[&Liar]);
        assert_eq!(head(&kept).unwrap().0, STORED);
        assert_eq!(restore(&kept, &[]).unwrap(), original);
        // a codec for another kind is never tried
        let jpeg = [&[0xff, 0xd8, 0xff][..], &[0; 100]].concat();
        assert_eq!(head(&keep(&jpeg, &[&Zeros])).unwrap().0, STORED);
    }

    #[test]
    fn a_damaged_kept_form_never_reads_as_a_photo() {
        let original = png(10);
        let mut kept = keep(&original, &[]);
        let last = kept.len() - 1;
        kept[last] ^= 1;
        assert!(restore(&kept, &[]).is_err());
        assert!(restore(b"nope", &[]).is_err());
        let kept = keep(&png(1000), &[&Zeros]);
        assert!(restore(&kept, &[]).is_err(), "a device without the codec says so");
    }

    #[test]
    fn kinds_by_their_first_bytes() {
        assert_eq!(sniff(&[0xff, 0xd8, 0xff, 0xe1]), Kind::Jpeg);
        assert_eq!(sniff(b"\0\0\0\x18ftypheic"), Kind::Heic);
        assert_eq!(sniff(b"\0\0\0\x18ftypmp42"), Kind::Video);
        assert_eq!(sniff(b"II*\0rest"), Kind::RawTiff);
        assert_eq!(sniff(b"IIRO\x08\0\0\0"), Kind::RawTiff);
        assert_eq!(sniff(b"IIU\0\x08\0\0\0"), Kind::RawTiff);
        assert_eq!(sniff(b"\0\0\0\x18ftypcrx \0\0\0\x01"), Kind::Cr3);
        assert_eq!(sniff(b"FUJIFILMCCD-RAW 0201"), Kind::Raf);
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Kind::Webp);
        assert_eq!(sniff(b"hello"), Kind::Other);
    }
}
