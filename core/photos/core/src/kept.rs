//! How an original is kept (photos.md, What is kept): as it came, or made
//! smaller without loss by a codec that rebuilds it byte for byte. Keeping
//! proves the rebuild before it trusts the smaller form, and reading proves
//! it again against the original's hash.

pub use commonty_storage_media::kept::{head, stored_head, streamed_head, HEAD, STORED};

/// What a file is, from its first bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Jpeg,
    Png,
    Heic,
    Webp,
    Gif,
    Tiff,
    Jxl,
    Avif,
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
    if at(0, &[0xff, 0x0a]) || at(0, b"\0\0\0\x0cJXL \r\n\x87\n") { return Kind::Jxl; }
    if crate::raw::plain_tiff(b) { return Kind::Tiff; }
    match crate::raw::form(b) {
        Some(crate::raw::Form::Tiff { .. }) => return Kind::RawTiff,
        Some(crate::raw::Form::Cr3) => return Kind::Cr3,
        Some(crate::raw::Form::Raf) => return Kind::Raf,
        None => {}
    }
    if at(4, b"ftyp") {
        let brand = b.get(8..12).unwrap_or_default();
        return match brand {
            b"avif" | b"avis" => Kind::Avif,
            // the box both share: AVIF where the file says it is that as well
            b"mif1" | b"msf1" if brands(b).any(|b| b == b"avif") => Kind::Avif,
            b"heic" | b"heix" | b"mif1" | b"msf1" | b"heim" | b"heis" => Kind::Heic,
            _ => Kind::Video,
        };
    }
    if at(0, &[0x1a, 0x45, 0xdf, 0xa3]) || (at(0, b"RIFF") && at(8, b"AVI ")) { return Kind::Video; }
    Kind::Other
}

// the other kinds a file says it is, in its first box
fn brands(b: &[u8]) -> impl Iterator<Item = &[u8]> {
    let end = b.get(..4).map_or(0, |n| u32::from_be_bytes([n[0], n[1], n[2], n[3]]) as usize).min(b.len()).min(256);
    b.get(16..end).unwrap_or_default().chunks_exact(4)
}

/// A lossless codec for one kind of file. `shrink` may decline (None).
pub trait Codec: Send + Sync {
    fn id(&self) -> u8;
    fn kind(&self) -> Kind;
    fn shrink(&self, original: &[u8]) -> Option<Vec<u8>>;
    fn restore(&self, shrunk: &[u8]) -> Result<Vec<u8>, String>;
}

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
    [&streamed_head(id, original.len() as u64, &hash)[..], &body].concat()
}

/// A video kept streamable (mp4.rs): its index first, when that rebuilds the
/// original byte for byte; else as it came. Not smaller, but faster to play.
pub fn keep_streamable(original: &[u8], codec: &dyn Codec) -> Vec<u8> {
    let hash = *blake3::hash(original).as_bytes();
    let (id, body) = match codec.shrink(original) {
        Some(s) if codec.restore(&s).is_ok_and(|back| back == original) => (codec.id(), s),
        _ => (STORED, original.to_vec()),
    };
    [&streamed_head(id, original.len() as u64, &hash)[..], &body].concat()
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
        assert_eq!(sniff(&[0xff, 0x0a, 0, 0]), Kind::Jxl);
        assert_eq!(sniff(b"\0\0\0\x0cJXL \r\n\x87\n\0\0"), Kind::Jxl);
        assert_eq!(sniff(b"\0\0\0\x18ftypavif\0\0\0\0avifmif1"), Kind::Avif);
        assert_eq!(sniff(b"\0\0\0\x1cftypmif1\0\0\0\0mif1avifmiaf"), Kind::Avif);
        assert_eq!(sniff(b"\0\0\0\x18ftypmif1\0\0\0\0mif1heicavif"), Kind::Heic);
        assert_eq!(sniff(b"hello"), Kind::Other);
    }

    // both are TIFFs: a first directory that is the picture, or a camera's
    #[test]
    fn a_tiff_and_a_cameras_raw_file_are_told_apart() {
        let file = |tags: &[(u16, u32)]| {
            let mut b = [&b"II*\0"[..], &8u32.to_le_bytes(), &(tags.len() as u16).to_le_bytes()].concat();
            for (tag, v) in tags { b.extend([&tag.to_le_bytes()[..], &4u16.to_le_bytes(), &1u32.to_le_bytes(), &v.to_le_bytes()].concat()); }
            b.extend([0; 4]);
            b
        };
        let plain = [(0x100, 48), (0x101, 32), (0x103, 5), (0x106, 2)];
        assert_eq!(sniff(&file(&plain)), Kind::Tiff);
        for (tag, v, why) in [(0xfe, 1, "a small preview first"), (0xc612, 0x0401, "a DNG"), (0x106, 32803, "a sensor's colours"), (0x103, 65535, "a maker's packing"), (0x103, 6, "the old JPEG")] {
            let mut tags: Vec<_> = plain.into_iter().filter(|t| t.0 != tag).collect();
            tags.push((tag, v));
            tags.sort();
            assert_eq!(sniff(&file(&tags)), Kind::RawTiff, "{why}");
        }
        assert_eq!(sniff(&file(&[(0x10f, 9), (0x14a, 9)])), Kind::RawTiff);
        // the directory past what was read: written last, as programs do
        let mut far = b"II*\0\0\0\x01\0".to_vec();
        far.resize(4096, 0);
        assert_eq!(sniff(&far), Kind::Tiff);
        assert_eq!(sniff(&far[..100]), Kind::RawTiff);
        assert_eq!(sniff(b"II+\0\x08\0\0\0"), Kind::Tiff);
    }
}
