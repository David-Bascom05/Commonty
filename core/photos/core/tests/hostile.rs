//! Photos parses other people's files (shared albums, imports): no input
//! may panic, hang or run the stack out. Random bytes, and real shapes cut
//! and flipped, through every parser.
use commonty_photos_core::{exif, index, kept, mp4, pack, raw, takeout};
use kept::Codec;
use proptest::prelude::*;

fn every_parser(b: &[u8]) {
    let _ = exif::read(b);
    let _ = exif::raw_preview(b);
    let _ = exif::read_own(b);
    let _ = exif::shot(b);
    // a raw's previews from its first bytes, its length said far larger
    for total in [b.len() as u64, u64::MAX] {
        for s in raw::previews(b, total) { assert!(s.at.checked_add(s.len).is_some_and(|e| e <= total) && s.len <= raw::MOST); }
    }
    if let Some(p) = raw::preview(b) { assert!(raw::drawable(p)); }
    let _ = raw::details(b, Some(b));
    let _ = kept::sniff(b);
    let _ = kept::head(b);
    let _ = kept::restore(b, &[&mp4::Faststart]);
    let _ = mp4::streamable(b);
    let _ = mp4::Faststart.shrink(b);
    let _ = mp4::Faststart.restore(b);
    let _ = index::read_shard(b);
    let _ = index::read_summary(b);
    let _ = pack::table(b);
    let _ = takeout::parse(b);
    let name = String::from_utf8_lossy(b).into_owned();
    let _ = (takeout::part(&name), takeout::year(&name), takeout::special(&name));
    let _ = takeout::pair(&[name.clone(), format!("{name}.json"), format!("{name}-edited.jpg")]);
}

// a JPEG with an EXIF block, a TIFF, an MP4 with its index last, a pack and
// an index shard, as the parsers' starting shapes
fn shapes() -> Vec<Vec<u8>> {
    let mut tiff = b"II*\0\x08\0\0\0\x02\0".to_vec();
    for (tag, kind, count, value) in [(0x8769u16, 4u16, 1u32, 40u32), (0x0201, 4, 1, 60)] {
        tiff.extend_from_slice(&tag.to_le_bytes()); tiff.extend_from_slice(&kind.to_le_bytes());
        tiff.extend_from_slice(&count.to_le_bytes()); tiff.extend_from_slice(&value.to_le_bytes());
    }
    tiff.resize(80, 0);
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1];
    jpeg.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
    jpeg.extend_from_slice(b"Exif\0\0");
    jpeg.extend_from_slice(&tiff);
    jpeg.extend_from_slice(&[0xff, 0xd9]);
    let bx = |k: &[u8; 4], body: &[u8]| [&((body.len() + 8) as u32).to_be_bytes()[..], k, body].concat();
    let stco = bx(b"stco", &[0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 30]);
    let mp4 = [bx(b"ftyp", b"isom"), bx(b"mdat", &[5; 40]), bx(b"moov", &bx(b"trak", &bx(b"mdia", &bx(b"minf", &bx(b"stbl", &stco)))))].concat();
    let p = pack::build(&[([1; 32], b"abc"), ([2; 32], b"de")]);
    let e = index::Entry { id: [3; 32], taken: 5, offset_minutes: 60, bytes: 9, width: 2, height: 2, media: index::Media::Video, flags: 1, sure: Default::default(), duration_ms: 7 };
    // camera raw: a NEF-shaped file with a JPEG in a SubIFD, a CR3 with
    // its PRVW box and Canon's metadata box, a RAF's header
    let pic = [&[0xff, 0xd8, 0xff, 0xc0, 0, 11, 8, 0, 16, 0, 16, 1, 1, 0x11, 0, 0xff, 0xda, 0, 2][..], &[0x55; 80], &[0xff, 0xd9]].concat();
    let nef = raw::sample(&pic, 6, "2024:09:29 21:41:45");
    let mut prvw = vec![0u8; 16];
    prvw[12..16].copy_from_slice(&(pic.len() as u32).to_be_bytes());
    prvw.extend_from_slice(&pic);
    let prvw_uuid = [0xea, 0xf4, 0x2b, 0x5e, 0x1c, 0x98, 0x4b, 0x88, 0xb9, 0xfb, 0xb7, 0xdc, 0x40, 0x6e, 0x4d, 0x16];
    let meta_uuid = [0x85, 0xc0, 0xb6, 0x87, 0x82, 0x0f, 0x11, 0xe0, 0x81, 0x11, 0xf4, 0xce, 0x46, 0x2b, 0x6a, 0x48];
    // CMT2: a TIFF whose first IFD is the Exif IFD, DateTimeOriginal at 26
    let mut cmt2 = b"II*\0\x08\0\0\0\x01\0".to_vec();
    for v in [0x9003u16, 2] { cmt2.extend_from_slice(&v.to_le_bytes()); }
    for v in [20u32, 26, 0] { cmt2.extend_from_slice(&v.to_le_bytes()); }
    cmt2.extend_from_slice(b"2021:05:06 07:08:09\0");
    let meta = bx(b"uuid", &[&meta_uuid[..], &bx(b"CMT1", &nef[..240]), &bx(b"CMT2", &cmt2)].concat());
    let cr3 = [bx(b"ftyp", b"crx \0\0\0\x01crx isom"), bx(b"moov", &meta), bx(b"uuid", &[&prvw_uuid[..], &[0; 8], &bx(b"PRVW", &prvw)].concat()), bx(b"mdat", &[7; 64])].concat();
    let mut raf = b"FUJIFILMCCD-RAW 0201FF383501".to_vec();
    raf.resize(84, 0);
    raf.extend_from_slice(&100u32.to_be_bytes());
    raf.extend_from_slice(&(pic.len() as u32).to_be_bytes());
    raf.resize(100, 0);
    raf.extend_from_slice(&pic);
    vec![jpeg, tiff, mp4, p, index::shard(&[e]), nef, cr3, raf]
}

#[test]
fn the_raw_shapes_read_whole() {
    let s = shapes();
    for raw in &s[5..] { assert!(raw::preview(raw).is_some(), "{:?}", &raw[..16]); }
    assert_eq!(kept::sniff(&s[6]), kept::Kind::Cr3);
    let d = exif::read(&s[6]);
    assert_eq!((d.orientation, d.camera.as_deref()), (Some(6), Some("NIKON Z 50")), "the CR3's CMT1");
    assert_eq!(d.taken, exif::parse_local("2021:05:06 07:08:09"), "the CR3's CMT2");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, ..ProptestConfig::default() })]

    #[test]
    fn random_bytes_never_panic(b in proptest::collection::vec(any::<u8>(), 0..512)) {
        every_parser(&b);
    }

    #[test]
    fn real_shapes_cut_and_flipped_never_panic(which in 0usize..8, cut in any::<usize>(), flips in proptest::collection::vec((any::<usize>(), any::<u8>()), 0..8)) {
        let mut b = shapes().swap_remove(which);
        for (at, x) in flips { let n = b.len(); if n > 0 { b[at % n] ^= x; } }
        let n = b.len();
        b.truncate(cut % (n + 1));
        every_parser(&b);
    }
}
