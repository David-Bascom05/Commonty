//! Photos parses other people's files (shared albums, imports): no input
//! may panic, hang or run the stack out. Random bytes, and real shapes cut
//! and flipped, through every parser.
use commonty_photos_core::{exif, index, kept, mp4, pack, takeout};
use kept::Codec;
use proptest::prelude::*;

fn every_parser(b: &[u8]) {
    let _ = exif::read(b);
    let _ = exif::raw_preview(b);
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
    let e = index::Entry { id: [3; 32], taken: 5, offset_minutes: 60, bytes: 9, width: 2, height: 2, media: index::Media::Video, flags: 1, duration_ms: 7 };
    vec![jpeg, tiff, mp4, p, index::shard(&[e])]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, ..ProptestConfig::default() })]

    #[test]
    fn random_bytes_never_panic(b in proptest::collection::vec(any::<u8>(), 0..512)) {
        every_parser(&b);
    }

    #[test]
    fn real_shapes_cut_and_flipped_never_panic(which in 0usize..5, cut in any::<usize>(), flips in proptest::collection::vec((any::<usize>(), any::<u8>()), 0..8)) {
        let mut b = shapes().swap_remove(which);
        for (at, x) in flips { let n = b.len(); if n > 0 { b[at % n] ^= x; } }
        let n = b.len();
        b.truncate(cut % (n + 1));
        every_parser(&b);
    }
}
