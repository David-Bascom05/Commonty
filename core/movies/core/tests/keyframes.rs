use commonty_movies_core::keyframes::keyframes;
use commonty_movies_core::probe::At;

// Matroska elements with short ids and sizes
fn el(id: &[u8], body: &[u8]) -> Vec<u8> { [id, &(body.len() as u32 | 0x1000_0000).to_be_bytes(), body].concat() }

const CUES: &[u8] = &[0x1C, 0x53, 0xBB, 0x6B];

// a film whose Cues sit after its cluster, found by the seek head, with a
// cue for the sound's track among the picture's (track 1)
fn mkv(scale: u32, cues: &[(u32, u8)]) -> Vec<u8> {
    let points: Vec<u8> = cues.iter().flat_map(|(t, track)| el(&[0xBB], &[el(&[0xB3], &t.to_be_bytes()), el(&[0xB7], &el(&[0xF7], &[*track]))].concat())).collect();
    let info = el(&[0x15, 0x49, 0xA9, 0x66], &el(&[0x2A, 0xD7, 0xB1], &scale.to_be_bytes()));
    let track = |n: u8, kind: u8| el(&[0xAE], &[el(&[0xD7], &[n]), el(&[0x83], &[kind])].concat());
    let tracks = el(&[0x16, 0x54, 0xAE, 0x6B], &[track(2, 2), track(1, 1)].concat());
    let cluster = el(&[0x1F, 0x43, 0xB6, 0x75], &[0; 300]);
    let seek = |at: u32| el(&[0x11, 0x4D, 0x9B, 0x74], &el(&[0x4D, 0xBB], &[el(&[0x53, 0xAB], CUES), el(&[0x53, 0xAC], &at.to_be_bytes())].concat()));
    let at = (seek(0).len() + info.len() + tracks.len() + cluster.len()) as u32;
    let body = [seek(at), info, tracks, cluster, el(CUES, &points)].concat();
    [el(&[0x1A, 0x45, 0xDF, 0xA3], &[0; 4]), el(&[0x18, 0x53, 0x80, 0x67], &body)].concat()
}

fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> { [&(8 + body.len() as u32).to_be_bytes()[..], kind, body].concat() }
fn ints(n: &[u32]) -> Vec<u8> { n.iter().flat_map(|x| x.to_be_bytes()).collect() }

// 100 pictures at 25 a second (times in 1/1000), keyframes 1, 51 and 76,
// shown two pictures after they are decoded, which the edit list takes back
fn mp4() -> Vec<u8> {
    let hdlr = |k: &[u8; 4]| bx(b"hdlr", &[&[0; 8][..], k, &[0; 12]].concat());
    let table = bx(b"stbl", &[
        bx(b"stts", &ints(&[0, 2, 60, 40, 40, 40])), bx(b"ctts", &ints(&[0, 2, 50, 80, 50, 120])), bx(b"stss", &ints(&[0, 3, 1, 51, 76])),
    ].concat());
    let video = bx(b"trak", &[
        bx(b"edts", &bx(b"elst", &ints(&[0, 2, 0, u32::MAX, 0x10000, 4000, 80, 0x10000]))),
        bx(b"mdia", &[bx(b"mdhd", &ints(&[0, 0, 0, 1000, 4000, 0])), hdlr(b"vide"), bx(b"minf", &table)].concat()),
    ].concat());
    let sound = bx(b"trak", &bx(b"mdia", &hdlr(b"soun")));
    [bx(b"ftyp", b"isom"), bx(b"mdat", &[0; 40]), bx(b"moov", &[sound, video].concat())].concat()
}

#[test]
fn a_matroska_film_says_where_its_keyframes_are() {
    let f = mkv(1_000_000, &[(0, 1), (7090, 1), (7000, 2), (14181, 1)]);
    assert_eq!(keyframes("mkv", &f), Some(vec![0, 7090, 14181]));
    // its own clock: a tenth of a millisecond
    assert_eq!(keyframes("webm", &mkv(100_000, &[(5, 1), (70_905, 1)])), Some(vec![0, 7090]));
    assert_eq!(keyframes("mkv", &mkv(1_000_000, &[(7000, 2)])), None, "none of the picture's");
    assert_eq!(keyframes("avi", &f), None);
}

#[test]
fn an_mp4_says_where_its_keyframes_are() {
    // the last is shown a picture later than the first two: 75 * 40 + 120 - 80
    assert_eq!(keyframes("mp4", &mp4()), Some(vec![0, 2040, 3040]));
}

#[test]
fn a_damaged_index_is_none_and_never_a_panic() {
    struct Lying(Vec<u8>);
    impl At for Lying {
        fn size(&self) -> u64 { u64::MAX }
        fn read_at(&self, at: u64, len: usize) -> Option<Vec<u8>> { self.0.read_at(at, len) }
    }
    for (kind, good) in [("mkv", mkv(1_000_000, &[(0, 1), (7090, 1)])), ("mp4", mp4())] {
        for cut in 0..good.len() { let _ = keyframes(kind, &good[..cut].to_vec()); }
        for i in 0..good.len() {
            for x in [0x00, 0x01, 0x7f, 0xff] {
                let mut b = good.clone();
                b[i] = x;
                let _ = keyframes(kind, &b);
                let _ = keyframes(kind, &Lying(b));
            }
        }
    }
}
