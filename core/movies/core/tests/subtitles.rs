use commonty_movies_core::subtitles::{mkv_text, mkv_text_by_index, mp4_text, parse_text, vtt, Cue};
use proptest::prelude::*;

#[test]
fn srt_becomes_webvtt() {
    let srt = "\u{feff}1\r\n00:00:01,500 --> 00:00:03,000\r\n<i>Hello</i> there\r\n{\\an8}second line\r\n\r\n2\r\n00:01:02,000 --> 00:01:04,250\r\nA --> B\r\n\r\nbroken\r\nnot a cue\r\n";
    let cues = parse_text(srt.as_bytes());
    assert_eq!(cues, [
        Cue { start_ms: 1500, end_ms: 3000, text: "Hello there\nsecond line".into() },
        Cue { start_ms: 62_000, end_ms: 64_250, text: "A --> B".into() },
    ]);
    let out = vtt(&cues);
    assert!(out.starts_with("WEBVTT\n\n00:00:01.500 --> 00:00:03.000\nHello there\nsecond line\n\n"), "{out}");
    assert!(!out.contains("A --> B"), "an arrow in the text never ends a cue");
}

#[test]
fn webvtt_reads_with_its_settings() {
    let v = "WEBVTT\n\n00:05.000 --> 00:06.000 align:start\nshort form\n\nNOTE a comment\n\n01:00:00.000 --> 01:00:01.000\nan hour in\n";
    let cues = parse_text(v.as_bytes());
    assert_eq!(cues.len(), 2);
    assert_eq!((cues[0].start_ms, cues[1].start_ms), (5000, 3_600_000));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]
    #[test]
    fn any_text_never_panics(b in proptest::collection::vec(any::<u8>(), 0..2048)) {
        let cues = parse_text(&b);
        let out = vtt(&cues);
        prop_assert!(out.starts_with("WEBVTT"));
        let _ = mkv_text(&b);
        let _ = mp4_text(&b);
        let _ = mkv_text_by_index(&b);
    }
}

// ---- Matroska files built here: their text tracks as real files hold them ----

fn id_bytes(id: u32) -> Vec<u8> {
    let b = id.to_be_bytes();
    let skip = b.iter().position(|x| *x != 0).unwrap_or(3);
    b[skip..].to_vec()
}
fn el(id: u32, body: &[u8]) -> Vec<u8> {
    let mut out = id_bytes(id);
    out.push(0x01);
    out.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
    out.extend_from_slice(body);
    out
}
fn uint_el(id: u32, v: u64) -> Vec<u8> { el(id, &v.to_be_bytes()) }

/// A text track entry; `encoding` is the track's ContentEncodings body
fn track(number: u64, codec: &str, lang: &str, encoding: Option<Vec<u8>>) -> Vec<u8> {
    let mut e = [uint_el(0xD7, number), uint_el(0x83, 17), el(0x86, codec.as_bytes()), el(0x22_B59C, lang.as_bytes())].concat();
    if let Some(enc) = encoding { e.extend(el(0x6D80, &el(0x6240, &enc))); }
    el(0xAE, &e)
}
fn compression(algo: u64, settings: Option<&[u8]>) -> Vec<u8> {
    let mut c = uint_el(0x4254, algo);
    if let Some(s) = settings { c.extend(el(0x4255, s)); }
    [uint_el(0x5031, 0), uint_el(0x5032, 1), uint_el(0x5033, 0), el(0x5034, &c)].concat()
}
/// A cue as a BlockGroup of the track: its time in the cluster, its length
fn cue(track: u64, at_ms: i16, len_ms: u64, payload: &[u8]) -> Vec<u8> {
    let mut block = vec![0x80 | track as u8];
    block.extend_from_slice(&at_ms.to_be_bytes());
    block.push(0);
    block.extend_from_slice(payload);
    el(0xA0, &[el(0xA1, &block), uint_el(0x9B, len_ms)].concat())
}
fn mkv(tracks: &[Vec<u8>], clusters: &[(u64, Vec<Vec<u8>>)]) -> Vec<u8> {
    let info = el(0x1549_A966, &uint_el(0x2A_D7B1, 1_000_000));
    let tr = el(0x1654_AE6B, &tracks.concat());
    let cl: Vec<u8> = clusters.iter().flat_map(|(t, blocks)| el(0x1F43_B675, &[uint_el(0xE7, *t), blocks.concat()].concat())).collect();
    let seg = el(0x1853_8067, &[info, tr, cl].concat());
    [el(0x1A45_DFA3, &el(0x4282, b"matroska")), seg].concat()
}
struct Mem(Vec<u8>);
impl commonty_movies_core::probe::At for Mem {
    fn size(&self) -> u64 { self.0.len() as u64 }
    fn read_at(&self, at: u64, len: usize) -> Option<Vec<u8>> {
        let a = usize::try_from(at).ok()?;
        (a <= self.0.len()).then(|| self.0[a..self.0.len().min(a + len)].to_vec())
    }
}
fn words(t: &commonty_movies_core::subtitles::TextTrack) -> Vec<(u64, &str)> { t.cues.iter().map(|c| (c.start_ms, c.text.as_str())).collect() }

#[test]
fn a_text_track_of_a_matroska_file_is_read_with_its_times() {
    let file = mkv(&[track(2, "S_TEXT/UTF8", "eng", None)], &[(0, vec![cue(2, 1500, 2000, b"Hello")]), (60_000, vec![cue(2, -500, 1000, b"A minute in")])]);
    let t = mkv_text(&Mem(file));
    assert_eq!(t.len(), 1);
    assert_eq!(words(&t[0]), [(1500, "Hello"), (59_500, "A minute in")]);
    assert_eq!(t[0].cues[0].end_ms, 3500);
}

fn zlib(b: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    std::io::Write::write_all(&mut e, b).unwrap();
    e.finish().unwrap()
}

#[test]
fn a_zlib_compressed_text_track_is_read() {
    // mkvmerge made these by default until 2013: each block's text deflated
    let file = mkv(&[track(2, "S_TEXT/UTF8", "eng", Some(compression(0, None)))], &[(0, vec![cue(2, 1000, 2000, &zlib(b"Hello\nthere")), cue(2, 4000, 1000, &zlib(b"Again"))])]);
    let t = mkv_text(&Mem(file));
    assert_eq!(words(&t[0]), [(1000, "Hello\nthere"), (4000, "Again")]);
    assert_eq!(t[0].unread, None);
}

// a small file that unpacks to gigabytes: refused by the cue and by the track
#[test]
fn a_track_that_unpacks_to_more_than_a_films_words_is_refused() {
    let bomb = zlib(&vec![b'a'; 50 << 20]);
    assert!(bomb.len() < 64 << 10, "small as it stands in the file");
    let packed = |blocks: Vec<Vec<u8>>| mkv(&[track(2, "S_TEXT/UTF8", "eng", Some(compression(0, None))), track(3, "S_TEXT/UTF8", "ger", None)], &[(0, blocks)]);
    let t = mkv_text(&Mem(packed(vec![cue(2, 0, 1000, &bomb), cue(3, 0, 1000, b"Hallo")])));
    assert!(t[0].cues.is_empty());
    assert_eq!(t[0].unread.as_deref(), Some("more text than a film has"));
    assert_eq!(words(&t[1]), [(0, "Hallo")]);
    // each cue as large as one may be, 20,000 of them: 1.2 GB
    let full = cue(2, 0, 1000, &zlib(&vec![b'a'; 64 << 10]));
    let t = mkv_text(&Mem(packed(vec![full; 20_000])));
    assert!(t[0].cues.is_empty());
    assert_eq!(t[0].unread.as_deref(), Some("more text than a film has"));
}

#[test]
fn a_header_stripped_text_track_is_read() {
    // the bytes every block began with are kept once, in the track
    let file = mkv(&[track(2, "S_TEXT/UTF8", "fre", Some(compression(3, Some(b"Bonj"))))], &[(0, vec![cue(2, 1000, 2000, b"our")])]);
    let t = mkv_text(&Mem(file));
    assert_eq!(words(&t[0]), [(1000, "Bonjour")]);
}

#[test]
fn a_track_compressed_in_a_way_this_cannot_undo_says_so_and_shows_no_noise() {
    let file = mkv(&[track(2, "S_TEXT/UTF8", "eng", Some(compression(1, None))), track(3, "S_TEXT/UTF8", "ger", None)],
        &[(0, vec![cue(2, 1000, 2000, b"BZh9garbage"), cue(3, 1000, 2000, b"Hallo")])]);
    let t = mkv_text(&Mem(file));
    assert_eq!(t.len(), 2);
    assert!(t[0].cues.is_empty(), "no cue made of compressed bytes");
    assert_eq!(t[0].unread.as_deref(), Some("bzip2 compression"));
    assert_eq!(words(&t[1]), [(1000, "Hallo")]);
    assert_eq!(t[1].unread, None);
}

#[test]
fn a_subtitle_file_in_utf16_or_windows_1252_is_read_as_text() {
    let srt = "1\n00:00:01,000 --> 00:00:02,000\nCaf\u{e9} \u{2014} \u{201c}d\u{e9}j\u{e0} vu\u{201d}\n\n";
    // UTF-16 with a byte order mark, as some tools write it
    let mut le = vec![0xFF, 0xFE];
    le.extend(srt.encode_utf16().flat_map(|u| u.to_le_bytes()));
    assert_eq!(parse_text(&le)[0].text, "Caf\u{e9} \u{2014} \u{201c}d\u{e9}j\u{e0} vu\u{201d}");
    let mut be = vec![0xFE, 0xFF];
    be.extend(srt.encode_utf16().flat_map(|u| u.to_be_bytes()));
    assert_eq!(parse_text(&be)[0].text, "Caf\u{e9} \u{2014} \u{201c}d\u{e9}j\u{e0} vu\u{201d}");
    // windows-1252, which is what a Western file that is not UTF-8 is
    let cp: Vec<u8> = b"1\n00:00:01,000 --> 00:00:02,000\nCaf\xe9 \x97 \x93d\xe9j\xe0 vu\x94\n\n".to_vec();
    assert_eq!(parse_text(&cp)[0].text, "Caf\u{e9} \u{2014} \u{201c}d\u{e9}j\u{e0} vu\u{201d}");
}

#[test]
fn an_ass_file_beside_a_film_is_read_for_its_dialogue() {
    let ass = "[Script Info]\nTitle: x\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
Dialogue: 0,0:00:01.50,0:00:03.00,Default,,0,0,0,,{\\an8}Hello, there\\Nsecond line\nComment: 0,0:00:04.00,0:00:05.00,Default,,0,0,0,,not shown\nDialogue: 0,1:02:03.25,1:02:04.00,Default,,0,0,0,,An hour in\n";
    let cues = parse_text(ass.as_bytes());
    assert_eq!(cues, [
        Cue { start_ms: 1500, end_ms: 3000, text: "Hello, there\nsecond line".into() },
        Cue { start_ms: 3_723_250, end_ms: 3_724_000, text: "An hour in".into() },
    ]);
}

fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> { [&((8 + body.len()) as u32).to_be_bytes()[..], kind, body].concat() }
fn nums(v: &[u32]) -> Vec<u8> { v.iter().flat_map(|n| n.to_be_bytes()).collect() }

// one long line, named again and again by a small file, as an MP4's sample
// table and as a Matroska file's index: no track comes to more than a film's
// words, however often they are named
#[test]
fn a_line_named_many_times_ends_as_too_much() {
    const TIMES: u32 = 40_000;
    let long = 60_000usize;
    let sample = [&(long as u16).to_be_bytes()[..], &vec![b'a'; long]].concat();
    let mdat = atom(b"mdat", &sample);
    let stbl = [atom(b"stsd", &[nums(&[0, 1]), atom(b"tx3g", &[0; 8])].concat()), atom(b"stts", &nums(&[0, 1, TIMES, 100])),
        atom(b"stsz", &nums(&[0, sample.len() as u32, TIMES])), atom(b"stsc", &nums(&[0, 1, 1, 1, 1])),
        atom(b"stco", &[nums(&[0, TIMES]), nums(&vec![8; TIMES as usize])].concat())].concat();
    let mut hdlr = vec![0u8; 24];
    hdlr[8..12].copy_from_slice(b"sbtl");
    let mdia = [atom(b"mdhd", &nums(&[0, 0, 0, 1000, 0, 0])), atom(b"hdlr", &hdlr), atom(b"minf", &atom(b"stbl", &stbl))].concat();
    let film = [mdat, atom(b"moov", &atom(b"trak", &atom(b"mdia", &mdia)))].concat();
    assert!(film.len() < 300_000, "a small file");
    let t = mp4_text(&Mem(film));
    assert_eq!((t.len(), t[0].cues.len(), t[0].unread.as_deref()), (1, 0, Some("more text than a film has")));

    let line = cue(2, 0, 1000, &vec![b'a'; long]);
    let head = [el(0x1549_A966, &uint_el(0x2A_D7B1, 1_000_000)), el(0x1654_AE6B, &track(2, "S_TEXT/UTF8", "eng", None))].concat();
    let time = uint_el(0xE7, 0);
    // the index stands before the cluster, so its length is known once written
    let index = |cluster: u64| {
        let place = el(0xB7, &[uint_el(0xF7, 2), uint_el(0xF1, cluster), uint_el(0xF0, time.len() as u64)].concat());
        el(0x1C53_BB6B, &el(0xBB, &place).repeat(TIMES as usize))
    };
    let at = (head.len() + index(0).len()) as u64;
    let seg = [head.clone(), index(at), el(0x1F43_B675, &[time.clone(), line].concat())].concat();
    let film = [el(0x1A45_DFA3, &el(0x4282, b"matroska")), el(0x1853_8067, &seg)].concat();
    let t = mkv_text_by_index(&Mem(film));
    assert_eq!((t.len(), t[0].cues.len(), t[0].unread.as_deref()), (1, 0, Some("more text than a film has")));
}
