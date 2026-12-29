use commonty_movies_convert::hls::{master, subtitle, Cuts, Cutter};

fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> { [&(8 + body.len() as u32).to_be_bytes()[..], kind, body].concat() }
fn ints(n: &[u32]) -> Vec<u8> { n.iter().flat_map(|x| x.to_be_bytes()).collect() }

fn init(began: u32) -> Vec<u8> {
    let trak = |id: u32, scale: u32, kind: &[u8; 4]| bx(b"trak", &[
        bx(b"tkhd", &ints(&[0, 0, 0, id])), bx(b"edts", &bx(b"elst", &ints(&[0, 1, 0, began, 0x10000]))),
        bx(b"mdia", &[bx(b"mdhd", &ints(&[0, 0, 0, scale])), bx(b"hdlr", &[&[0; 8][..], kind].concat())].concat()),
    ].concat());
    let trex = |id: u32| bx(b"trex", &ints(&[0, id, 1, 0, 0, 0x1_0000]));
    [bx(b"ftyp", b"iso5"), bx(b"moov", &[trak(1, 1000, b"vide"), trak(2, 48000, b"soun"), bx(b"mvex", &[trex(1), trex(2)].concat())].concat())].concat()
}

// a fragment: the picture decoded at `at` ms and shown `later` ms after, a
// keyframe first or not, the sound beside it
fn fragment(at: u64, later: i32, key: bool) -> Vec<u8> {
    let tfdt = |t: u64| bx(b"tfdt", &[&ints(&[0x100_0000])[..], &t.to_be_bytes()].concat());
    let first = if key { 0x200_0000 } else { 0x101_0000 };
    let video = bx(b"traf", &[bx(b"tfhd", &ints(&[0x2_0020, 1, 0x101_0000])), tfdt(at), bx(b"trun", &ints(&[0x100_0805, 1, 0, first, later as u32]))].concat());
    let sound = bx(b"traf", &[bx(b"tfhd", &ints(&[0x2_0000, 2])), tfdt(at * 48), bx(b"trun", &ints(&[0, 1]))].concat());
    [bx(b"moof", &[video, sound].concat()), bx(b"mdat", &[7; 9])].concat()
}
fn times(piece: &[u8]) -> Vec<u64> {
    (0..piece.len().saturating_sub(16)).filter(|i| &piece[*i..i + 4] == b"tfdt").map(|i| u64::from_be_bytes(piece[i + 8..i + 16].try_into().unwrap())).collect()
}

#[test]
fn an_encoded_film_is_cut_evenly_with_no_crumb_at_the_end() {
    let c = Cuts::even(9500);
    assert_eq!((c.len(), c.ask(0), c.ask(2)), (3, 0.0, 8.0));
    assert_eq!(Cuts::even(8900).len(), 2);
    assert_eq!(Cuts::even(0).len(), 1);
    let p = c.playlist();
    assert!(p.contains("#EXT-X-TARGETDURATION:4\n") && p.contains("#EXT-X-PLAYLIST-TYPE:VOD") && p.ends_with("#EXTINF:1.500,\n2.m4s\n#EXT-X-ENDLIST\n"), "{p}");
    assert_eq!((c.holding(0.0), c.holding(3.999), c.holding(4.0), c.holding(1e9)), (0, 0, 1, 2));
}

#[test]
fn a_copied_film_is_cut_at_its_own_keyframes() {
    let c = Cuts::at_keyframes(&[0, 2000, 7090, 9000, 14181, 14250, 21271, 30000], 30500).unwrap();
    // each at least four seconds long; none where another keyframe follows at once, nor right before the end
    assert!(c.playlist().contains("#EXTINF:7.090,\n0.m4s\n#EXTINF:7.160,\n1.m4s\n#EXTINF:7.021,\n2.m4s\n#EXTINF:9.229,\n3.m4s\n"), "{}", c.playlist());
    // asked for past the keyframe, or ffmpeg begins at the one before
    assert_eq!((c.ask(0), c.ask(1)), (0.0, 7.23));
    assert_eq!(Cuts::at_keyframes(&[0, 30_000], 40_000), None, "too far apart");
    assert_eq!(Cuts::at_keyframes(&[0, 5000], 40_000), None, "none near the end");
    assert_eq!(Cuts::at_keyframes(&[5000, 10_000], 12_000), None, "not from the start");
    assert_eq!(Cuts::at_keyframes(&[], 12_000), None);
}

#[test]
fn fragments_are_gathered_at_keyframes_with_the_films_own_time() {
    // encoded from piece 2: ffmpeg's times begin at 0, the film's at 8 s
    let cuts = Cuts::even(60_000);
    let mut c = Cutter::new(&cuts, 2);
    c.init(init(0)).unwrap();
    assert!(c.push(fragment(0, 0, true)).unwrap().is_empty());
    assert!(c.push(fragment(2000, 0, true)).unwrap().is_empty(), "a keyframe inside the piece");
    // a fragment past the cut that begins with no keyframe stays where it is
    assert!(c.push(fragment(4000, 0, false)).unwrap().is_empty());
    let out = c.push(fragment(4010, 0, true)).unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!((out[0].0, times(&out[0].1)), (2, vec![8000, 8000 * 48, 10_000, 10_000 * 48, 12_000, 12_000 * 48]));
    // nothing to show for a while: the pieces between are there, empty
    let out = c.push(fragment(13_000, 0, true)).unwrap();
    assert_eq!(out.iter().map(|(n, b)| (*n, b.is_empty())).collect::<Vec<_>>(), [(3, false), (4, true)]);
    assert_eq!((c.at(), c.end().0), (5, 5));

    // copied: the film's own times kept, a keyframe taken by when it is shown
    let cuts = Cuts::at_keyframes(&[0, 7090, 14181], 20_000).unwrap();
    let mut c = Cutter::new(&cuts, 0);
    c.init(init(0)).unwrap();
    c.push(fragment(0, 0, true)).unwrap();
    let out = c.push(fragment(7010, 79, true)).unwrap();
    assert_eq!((out.len(), times(&out[0].1)), (1, vec![0, 0]));
    assert_eq!(times(&c.end().1), vec![7010, 7010 * 48]);
}

#[test]
fn conversions_from_two_places_have_one_init() {
    let cuts = Cuts::even(60_000);
    let (a, b) = (Cutter::new(&cuts, 0).init(init(0)).unwrap(), Cutter::new(&cuts, 3).init(init(1289)).unwrap());
    assert_ne!(init(0), init(1289));
    assert!(!a.windows(4).any(|w| w == b"edts" || w == b"elst"));
    assert_eq!(a, b);
}

#[test]
fn damage_is_said_and_never_a_panic() {
    let cuts = Cuts::even(60_000);
    let (good_init, good) = (init(0), fragment(4000, 0, true));
    let run = |i: &[u8], f: &[u8]| { let mut c = Cutter::new(&cuts, 0); if c.init(i.to_vec()).is_ok() { let _ = c.push(f.to_vec()); let _ = c.end(); } };
    for cut in 0..good_init.len() { run(&good_init[..cut], &good); }
    for cut in 0..good.len() { run(&good_init, &good[..cut]); }
    for x in [0, 1, 8, 0x7f, 0xff] {
        for i in 0..good_init.len() { let mut b = good_init.clone(); b[i] = x; run(&b, &good); }
        for i in 0..good.len() { let mut b = good.clone(); b[i] = x; run(&good_init, &b); }
    }
}

#[test]
fn the_first_list_names_the_film_and_its_subtitles() {
    let m = master(5_000_000, "avc1.640028, mp4a.40.2", &["eng".into(), "de\"\n#X".into(), String::new()], Some(1));
    assert!(m.contains("NAME=\"1 eng\",LANGUAGE=\"eng\",DEFAULT=NO,") && m.contains("LANGUAGE=\"deX\",DEFAULT=YES,") && m.contains("NAME=\"3 \",DEFAULT=NO"), "{m}");
    assert!(m.ends_with("#EXT-X-STREAM-INF:BANDWIDTH=5000000,CODECS=\"avc1.640028, mp4a.40.2\",SUBTITLES=\"s\"\nv.m3u8\n"), "{m}");
    assert!(!master(1, "avc1.640028", &[], None).contains("SUBTITLES"));
    assert!(subtitle(1, 61_500).contains("#EXT-X-TARGETDURATION:62\n") && subtitle(1, 61_500).contains("#EXTINF:61.500,\nt1.vtt\n"));
}
