use commonty_movies_core::probe::{mime, probe, At};
use proptest::prelude::*;

fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = ((8 + body.len()) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(kind);
    v.extend_from_slice(body);
    v
}

fn full(kind: &[u8; 4], version: u8, body: &[u8]) -> Vec<u8> {
    let mut b = vec![version, 0, 0, 0];
    b.extend_from_slice(body);
    bx(kind, &b)
}

fn trak(handler: &[u8; 4], lang: u16, entry: Vec<u8>) -> Vec<u8> {
    let mut mdhd = vec![0u8; 16];
    mdhd.extend_from_slice(&lang.to_be_bytes());
    mdhd.extend_from_slice(&[0, 0]);
    let mut hdlr = vec![0u8; 4];
    hdlr.extend_from_slice(handler);
    hdlr.extend_from_slice(&[0; 12]);
    let mut stsd = 1u32.to_be_bytes().to_vec();
    stsd.extend_from_slice(&entry);
    let stbl = bx(b"stbl", &full(b"stsd", 0, &stsd));
    let minf = bx(b"minf", &stbl);
    bx(b"trak", &bx(b"mdia", &[full(b"mdhd", 0, &mdhd), full(b"hdlr", 0, &hdlr), minf].concat()))
}

fn lang(s: &str) -> u16 {
    s.bytes().fold(0u16, |v, c| (v << 5) | u16::from(c - b'`'))
}

// a moov at the end, as a camera writes it: H.264 High 4.0 and AAC LC
fn sample_mp4() -> Vec<u8> {
    let mut avc1 = vec![0u8; 78];
    avc1[24..26].copy_from_slice(&1920u16.to_be_bytes());
    avc1[26..28].copy_from_slice(&1080u16.to_be_bytes());
    avc1.extend_from_slice(&bx(b"avcC", &[1, 0x64, 0x00, 0x28, 0xff]));
    let mut mp4a = vec![0u8; 28];
    // ES descriptor, decoder config (AAC: 0x40), decoder specific (LC: 2)
    let dsi = [5, 2, 0x12, 0x10];
    let mut dcd = vec![4, 13 + dsi.len() as u8, 0x40, 0x15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    dcd.extend_from_slice(&dsi);
    let mut es = vec![3, 3 + dcd.len() as u8, 0, 1, 0];
    es.extend_from_slice(&dcd);
    mp4a.extend_from_slice(&full(b"esds", 0, &es));
    let mut mvhd = vec![0u8; 8];
    mvhd.extend_from_slice(&1000u32.to_be_bytes());
    mvhd.extend_from_slice(&5_400_000u32.to_be_bytes());
    mvhd.extend_from_slice(&[0; 80]);
    let moov = bx(b"moov", &[full(b"mvhd", 0, &mvhd), trak(b"vide", lang("und"), bx(b"avc1", &avc1)), trak(b"soun", lang("fra"), bx(b"mp4a", &mp4a))].concat());
    [bx(b"ftyp", b"isom"), bx(b"mdat", &[0; 5000]), moov].concat()
}

fn el(id: u32, body: &[u8]) -> Vec<u8> {
    let mut v = id.to_be_bytes().iter().copied().skip_while(|b| *b == 0).collect::<Vec<_>>();
    // eight-byte sizes, as some muxers write them
    v.push(0x01);
    v.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
    v.extend_from_slice(body);
    v
}

fn sample_mkv() -> Vec<u8> {
    let info = el(0x1549_A966, &[el(0x2A_D7B1, &1_000_000u32.to_be_bytes()), el(0x4489, &1_234_567f64.to_be_bytes())].concat());
    let video = el(0xAE, &[el(0x83, &[1]), el(0x86, b"V_MPEGH/ISO/HEVC"), el(0x63A2, &[1, 0x01, 0x60, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 0x78]),
        el(0xE0, &[el(0xB0, &3840u16.to_be_bytes()), el(0xBA, &2160u16.to_be_bytes())].concat())].concat());
    let audio = el(0xAE, &[el(0x83, &[2]), el(0x86, b"A_EAC3"), el(0x22_B59C, b"ger")].concat());
    let subs = el(0xAE, &[el(0x83, &[17]), el(0x86, b"S_TEXT/UTF8"), el(0x22_B59C, b"eng")].concat());
    let tracks = el(0x1654_AE6B, &[video, audio, subs].concat());
    // a cluster of unknown size, then whatever
    let mut cluster = vec![0x1F, 0x43, 0xB6, 0x75, 0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
    cluster.extend_from_slice(&[0xA3; 200]);
    let seg = [info, tracks, cluster].concat();
    let mut seg_el = vec![0x18, 0x53, 0x80, 0x67, 0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
    seg_el.extend_from_slice(&seg);
    [el(0x1A45_DFA3, &el(0x4282, b"matroska")), seg_el].concat()
}

#[test]
fn reads_an_mp4_with_its_index_at_the_end() {
    let f = sample_mp4();
    let p = probe("mp4", &f).unwrap();
    assert_eq!(p.duration_ms, 5_400_000);
    assert_eq!(p.tracks.len(), 2);
    assert_eq!((p.tracks[0].kind.as_str(), p.tracks[0].codec.as_str(), p.tracks[0].width, p.tracks[0].height), ("video", "avc1.640028", 1920, 1080));
    assert_eq!(p.tracks[0].language, "", "und says nothing");
    assert_eq!((p.tracks[1].kind.as_str(), p.tracks[1].codec.as_str(), p.tracks[1].language.as_str()), ("audio", "mp4a.40.2", "fra"));
    assert_eq!(mime(&p.tracks, false).unwrap(), "video/mp4; codecs=\"avc1.640028, mp4a.40.2\"");
}

#[test]
fn reads_a_matroska_head_up_to_its_first_cluster() {
    let f = sample_mkv();
    let p = probe("mkv", &f).unwrap();
    assert_eq!(p.duration_ms, 1_234_567);
    let kinds: Vec<(&str, &str, &str)> = p.tracks.iter().map(|t| (t.kind.as_str(), t.codec.as_str(), t.language.as_str())).collect();
    assert_eq!(kinds, [("video", "hvc1.1.6.L120.90", "eng"), ("audio", "ec-3", "ger"), ("text", "S_TEXT/UTF8", "eng")]);
    assert_eq!((p.tracks[0].width, p.tracks[0].height), (3840, 2160));
    assert_eq!(mime(&p.tracks, false).unwrap(), "video/mp4; codecs=\"hvc1.1.6.L120.90, ec-3\"");
}

#[test]
fn what_is_not_a_video_is_none() {
    assert!(probe("mp4", &b"not a video at all".to_vec()).is_none());
    assert!(probe("mkv", &b"\x1a\x45\xdf\xa3".to_vec()).is_none());
    assert!(probe("avi", &sample_mp4()).is_none());
    assert!(mime(&[], false).is_none());
    let old = commonty_movies_core::library::Track { kind: "video".into(), codec: "V_MPEG2".into(), ..Default::default() };
    assert!(mime(&[old], false).is_none(), "no MSE name: converted");
}

// only the index is read, never the film
#[test]
fn reads_only_the_index() {
    struct Counted(Vec<u8>, std::cell::Cell<u64>);
    impl At for Counted {
        fn size(&self) -> u64 { 1 << 34 }
        fn read_at(&self, at: u64, len: usize) -> Option<Vec<u8>> {
            self.1.set(self.1.get() + len as u64);
            let r = self.0.read_at(at, len)?;
            Some(r)
        }
    }
    // a 16 GiB file: the head's boxes, a huge mdat, the moov after it
    let moov_at_end = sample_mp4();
    let mut f = bx(b"ftyp", b"isom");
    let mdat_at = f.len() as u64;
    f.extend_from_slice(&1u32.to_be_bytes());
    f.extend_from_slice(b"mdat");
    let skip = (1u64 << 34) - 4096;
    f.extend_from_slice(&skip.to_be_bytes());
    let c = Counted(f, std::cell::Cell::new(0));
    // the moov past the real bytes is not there: nothing, quickly
    assert!(probe("mp4", &c).is_none());
    assert!(c.1.get() < 1024, "read {} bytes", c.1.get());
    let _ = (mdat_at, moov_at_end);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]
    #[test]
    fn any_bytes_never_panic(b in proptest::collection::vec(any::<u8>(), 0..4096)) {
        let _ = probe("mp4", &b);
        let _ = probe("mkv", &b);
    }

    #[test]
    fn damaged_samples_never_panic(at in 0usize..6000, x in any::<u8>(), cut in 0usize..6000) {
        for mut f in [sample_mp4(), sample_mkv()] {
            if at < f.len() { f[at] ^= x; }
            f.truncate(cut.max(1).min(f.len()));
            let _ = probe("mp4", &f);
            let _ = probe("mkv", &f);
        }
    }
}
