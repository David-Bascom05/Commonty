//! A made-up video for the tests: each picture and sound says which it is.
pub fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> { [&((body.len() + 8) as u32).to_be_bytes()[..], kind, body].concat() }
fn full(rows: &[u32]) -> Vec<u8> { std::iter::once(&0u32).chain(rows).flat_map(|v| v.to_be_bytes()).collect() }
fn words(w: &[u32]) -> Vec<u8> { w.iter().flat_map(|v| v.to_be_bytes()).collect() }

// one of its pictures or sounds: what it holds says which it is
pub fn bytes(track: u8, n: usize) -> Vec<u8> { format!("<{track}:{n:04}>").repeat(1 + n % 3).into_bytes() }

pub struct Made { pub file: Vec<u8> }
const KEYS: usize = 12;
// 60 pictures at 30 a second, a keyframe each 12, shown in another order than
// decoded (I P B B), beside sound of 1024 steps at 48 000; chunks of 5 and 7.
// `open`: a picture after a keyframe is shown before it
pub fn video(open: bool, more: &[u8]) -> Made {
    let (pics, sounds) = (60usize, 94usize);
    // shown: each group of 3 after the keyframe is P B B, so 3 1 2
    let shown = |i: usize| -> i64 {
        let (g, k) = ((i / KEYS * KEYS) as i64, (i % KEYS) as i64);
        if open && i >= KEYS { return g + match k { 0 => 2, 1 | 2 => k - 1, _ => k }; }
        if k == 0 { g } else { let t = (k - 1) / 3 * 3; g + t + [3, 1, 2][((k - 1) % 3) as usize].min(11 - t) }
    };
    let mut mdat = Vec::new();
    let (mut vc, mut ac, mut v, mut a) = (Vec::new(), Vec::new(), 0, 0);
    while v < pics || a < sounds {
        if v < pics { vc.push(mdat.len()); for _ in 0..5.min(pics - v) { mdat.extend(bytes(1, v)); v += 1; } }
        if a < sounds { ac.push(mdat.len()); for _ in 0..7.min(sounds - a) { mdat.extend(bytes(2, a)); a += 1; } }
    }
    let ftyp = bx(b"ftyp", b"isom\0\0\0\0mp42");
    let moov = |base: usize| {
        let places = |c: &[usize]| full(&std::iter::once(c.len() as u32).chain(c.iter().map(|o| (o + base) as u32)).collect::<Vec<_>>());
        let trak = |id: u32, kind: &[u8; 4], scale: u32, n: usize, lasts: u32, from: u32, chunks: &[usize], per: u32, ct: Option<Vec<u32>>, keys: bool| {
            let last = n as u32 % per;
            let mut sc = vec![1, 1, per, 1];
            if last > 0 { sc[0] = 2; sc.extend([chunks.len() as u32, last, 1]); }
            let mut stbl = [bx(b"stsd", &[&full(&[1])[..], &bx(if kind == b"vide" { b"avc1" } else { b"mp4a" }, &[7; 20])].concat()), bx(b"stts", &full(&[1, n as u32, lasts])), bx(b"stsc", &full(&sc)),
                bx(b"stsz", &full(&[&[0, n as u32][..], &(0..n).map(|i| bytes(id as u8, i).len() as u32).collect::<Vec<_>>()].concat())), bx(b"stco", &places(chunks))].concat();
            if let Some(ct) = ct { stbl.extend(bx(b"ctts", &full(&std::iter::once(n as u32).chain(ct.iter().flat_map(|c| [1, *c])).collect::<Vec<_>>()))); }
            if keys { stbl.extend(bx(b"stss", &full(&std::iter::once((n / KEYS) as u32).chain((0..n / KEYS).map(|k| (k * KEYS) as u32 + 1)).collect::<Vec<_>>()))); }
            let long = n as u32 * lasts;
            bx(b"trak", &[bx(b"tkhd", &words(&[3, 9, 9, id, 0, long / (scale / 600), 0, 0, 0])), bx(b"edts", &bx(b"elst", &full(&[1, (u64::from(n as u32 * lasts - if keys { 0 } else { from }) * 600 / u64::from(scale)) as u32, from, 0x10000]))),
                bx(b"tref", &bx(b"cdsc", &words(&[9]))),
                bx(b"mdia", &[bx(b"mdhd", &words(&[0, 9, 9, scale, long, 0])), bx(b"hdlr", &[&[0; 8][..], kind, &[0; 12]].concat()), bx(b"minf", &[bx(b"vmhd", &[0; 12]), bx(b"stbl", &stbl)].concat())].concat())].concat())
        };
        // decoded 2 pictures before the first is shown
        let ct = (0..pics).map(|i| ((shown(i) + 2 - i as i64) * 1000) as u32).collect();
        bx(b"moov", &[bx(b"mvhd", &words(&[0, 9, 9, 600, 1200, 0])), trak(1, b"vide", 30_000, pics, 1000, 2000, &vc, 5, Some(ct), true), trak(2, b"soun", 48_000, sounds, 1024, 1024, &ac, 7, None, false),
            bx(b"udta", b"taken at home"), more.to_vec()].concat())
    };
    let base = ftyp.len() + moov(0).len() + 8;
    Made { file: [ftyp, moov(base), bx(b"mdat", &mdat)].concat() }
}
