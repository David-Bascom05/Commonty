// An original read by range from its kept form (files-drive.md, What storage
// needs for it): for any range, the bytes are the original's, and a range of
// a streamable video reads only the kept bytes that cover it.
use commonty_photos_core::kept::{head, keep, keep_streamable, Original, STORED};
use commonty_photos_core::mp4::{self, Faststart};
use proptest::prelude::*;
use std::cell::Cell;

fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    [&((body.len() + 8) as u32).to_be_bytes()[..], kind, body].concat()
}

fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s as u8
        })
        .collect()
}

// ftyp, an optional free box, mdat, then a moov whose stco and co64 point
// into the mdat, then a trailing box: a camera's video before faststart
fn video(media: usize, free: usize, tail: usize, chunks: usize, seed: u64) -> Vec<u8> {
    let ftyp = bx(b"ftyp", b"isom\0\0\x02\0isomiso2mp41");
    let free = if free > 0 { bx(b"free", &vec![0; free]) } else { vec![] };
    let mdat = bx(b"mdat", &noise(media, seed));
    let first = (ftyp.len() + free.len() + 8) as u64;
    let offs: Vec<u64> = (0..chunks as u64).map(|i| first + i * media as u64 / chunks.max(1) as u64).collect();
    let stco: Vec<u8> = [&[0u8; 4][..], &(offs.len() as u32).to_be_bytes()]
        .concat()
        .into_iter()
        .chain(offs.iter().flat_map(|o| (*o as u32).to_be_bytes()))
        .collect();
    let co64: Vec<u8> = [&[0u8; 4][..], &(offs.len() as u32).to_be_bytes()]
        .concat()
        .into_iter()
        .chain(offs.iter().flat_map(|o| o.to_be_bytes()))
        .collect();
    let stbl = [bx(b"stco", &stco), bx(b"co64", &co64)].concat();
    let moov = bx(b"moov", &bx(b"trak", &bx(b"mdia", &bx(b"minf", &bx(b"stbl", &stbl)))));
    let tail = if tail > 0 { bx(b"udta", &noise(tail, seed + 1)) } else { vec![] };
    [ftyp, free, mdat, moov, tail].concat()
}

// reads of `kept`, counting the bytes asked for
fn reader<'a>(kept: &'a [u8], read: &'a Cell<u64>) -> impl FnMut(u64, u64) -> Result<Vec<u8>, String> + 'a {
    move |at, n| {
        read.set(read.get() + n);
        kept.get(at as usize..(at + n) as usize).map(<[u8]>::to_vec).ok_or_else(|| "past the end".to_string())
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 200, ..ProptestConfig::default() })]

    #[test]
    fn a_streamable_video_reads_by_range_as_its_original(
        media in 1usize..20_000, free in 0usize..64, tail in 0usize..300, chunks in 1usize..12, seed in any::<u64>(),
        ranges in proptest::collection::vec((any::<u64>(), 0u64..30_000), 1..16),
    ) {
        let original = video(media, free, tail, chunks, seed);
        let kept = keep_streamable(&original, &Faststart);
        prop_assert_eq!(head(&kept).unwrap().0, mp4::ID);
        let n = Cell::new(0);
        let mut read = reader(&kept, &n);
        let o = Original::open(&mut read, kept.len() as u64, &[]).unwrap();
        prop_assert_eq!(o.len(), original.len() as u64);
        for (start, len) in ranges {
            let start = start % (original.len() as u64 + 10);
            let end = (start + len).min(original.len() as u64) as usize;
            let want = original.get(start as usize..end).unwrap_or_default();
            prop_assert_eq!(o.read(&mut read, start, len).unwrap(), want);
        }
    }

    #[test]
    fn a_photo_kept_as_it_came_reads_by_range_as_it_is(
        len in 0usize..5000, seed in any::<u64>(), ranges in proptest::collection::vec((any::<u64>(), 0u64..6000), 1..16),
    ) {
        let original = [&b"\x89PNG\r\n\x1a\n"[..], &noise(len, seed)].concat();
        let kept = keep(&original, &[]);
        prop_assert_eq!(head(&kept).unwrap().0, STORED);
        let n = Cell::new(0);
        let mut read = reader(&kept, &n);
        let o = Original::open(&mut read, kept.len() as u64, &[]).unwrap();
        for (start, len) in ranges {
            let start = start % (original.len() as u64 + 10);
            let end = (start + len).min(original.len() as u64) as usize;
            let want = original.get(start as usize..end).unwrap_or_default();
            prop_assert_eq!(o.read(&mut read, start, len).unwrap(), want);
        }
    }
}

// a seek into the media reads that much of the kept form and no more: the
// index came once, at the open
#[test]
fn a_range_of_a_streamable_video_reads_only_what_covers_it() {
    let original = video(4_000_000, 0, 100, 8, 7);
    let kept = keep_streamable(&original, &Faststart);
    let n = Cell::new(0);
    let mut read = reader(&kept, &n);
    let o = Original::open(&mut read, kept.len() as u64, &[]).unwrap();
    assert!(n.get() < 1_000, "the open read {} bytes", n.get());
    n.set(0);
    assert_eq!(o.read(&mut read, 2_000_000, 4096).unwrap(), original[2_000_000..2_004_096]);
    assert_eq!(n.get(), 4096);
}

// a damaged or foreign kept form is an error, never other bytes
#[test]
fn a_damaged_kept_video_is_refused() {
    let original = video(1000, 0, 0, 2, 3);
    let mut kept = keep_streamable(&original, &Faststart);
    let n = Cell::new(0);
    // the original index's place moved past the file
    kept[45..53].copy_from_slice(&u64::MAX.to_be_bytes());
    assert!(Original::open(&mut reader(&kept, &n), kept.len() as u64, &[]).is_err());
    assert!(Original::open(&mut reader(b"nope", &n), 4, &[]).is_err());
    // a stored form whose length disagrees with its header
    let stored = keep(b"\x89PNG\r\n\x1a\nxyz", &[]);
    assert!(Original::open(&mut reader(&stored[..stored.len() - 1], &n), stored.len() as u64 - 1, &[]).is_err());
}
