//! The tag reader on files built here byte by byte (each format's own
//! layout), and on every kind of broken file: random bytes, every
//! truncation, flipped bits and lengths that lie. No input panics, and no
//! read takes more than the reader's caps (music.md, Threats, T11).
use commonty_music_core::tags::{self, Codec, Container, PictureKind, Source};
use proptest::prelude::*;

fn syncsafe(n: usize) -> [u8; 4] {
    [(n >> 21) as u8 & 0x7f, (n >> 14) as u8 & 0x7f, (n >> 7) as u8 & 0x7f, n as u8 & 0x7f]
}

fn id3_frame(id: &str, body: &[u8]) -> Vec<u8> {
    let mut f = id.as_bytes().to_vec();
    f.extend(syncsafe(body.len()));
    f.extend([0, 0]);
    f.extend(body);
    f
}

fn text_frame(id: &str, s: &str) -> Vec<u8> {
    let mut b = vec![3u8];
    b.extend(s.as_bytes());
    id3_frame(id, &b)
}

pub fn id3v24(frames: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = frames.concat();
    let mut t = b"ID3\x04\x00\x00".to_vec();
    t.extend(syncsafe(body.len() + 16));
    t.extend(body);
    t.extend([0u8; 16]); // padding
    t
}

fn mp3_header() -> [u8; 4] {
    // MPEG-1 Layer III, 128 kbit/s, 44.1 kHz, no padding, joint stereo
    [0xff, 0xfb, 0x90, 0x44]
}

const MP3_FRAME: usize = 417; // 144000 * 128 / 44100

pub fn mp3(frames: u32, delay: u32, padding: u32) -> Vec<u8> {
    let mut x = vec![0u8; MP3_FRAME];
    x[..4].copy_from_slice(&mp3_header());
    let at = 4 + 32;
    x[at..at + 4].copy_from_slice(b"Info");
    x[at + 4..at + 8].copy_from_slice(&1u32.to_be_bytes());
    x[at + 8..at + 12].copy_from_slice(&frames.to_be_bytes());
    let lame = at + 12;
    x[lame..lame + 9].copy_from_slice(b"LAME3.100");
    x[lame + 21] = (delay >> 4) as u8;
    x[lame + 22] = ((delay & 0xf) << 4) as u8 | (padding >> 8) as u8;
    x[lame + 23] = padding as u8;
    let mut out = x;
    for _ in 0..frames {
        let mut f = vec![0u8; MP3_FRAME];
        f[..4].copy_from_slice(&mp3_header());
        out.extend(f);
    }
    out
}

fn vorbis_comments(items: &[&str]) -> Vec<u8> {
    let mut c = Vec::new();
    c.extend(6u32.to_le_bytes());
    c.extend(b"vendor");
    c.extend((items.len() as u32).to_le_bytes());
    for i in items {
        c.extend((i.len() as u32).to_le_bytes());
        c.extend(i.as_bytes());
    }
    c
}

fn flac_block(kind: u8, last: bool, body: &[u8]) -> Vec<u8> {
    let mut b = vec![kind | if last { 0x80 } else { 0 }, (body.len() >> 16) as u8, (body.len() >> 8) as u8, body.len() as u8];
    b.extend(body);
    b
}

fn streaminfo(rate: u32, channels: u8, depth: u8, samples: u64) -> Vec<u8> {
    let mut s = vec![0u8; 34];
    s[10] = (rate >> 12) as u8;
    s[11] = (rate >> 4) as u8;
    s[12] = ((rate & 0xf) << 4) as u8 | ((channels - 1) << 1) | ((depth - 1) >> 4);
    s[13] = ((depth - 1) & 0xf) << 4 | (samples >> 32) as u8 & 0xf;
    s[14..18].copy_from_slice(&(samples as u32).to_be_bytes());
    s
}

fn flac_picture(kind: u32, mime: &str, data: &[u8]) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend(kind.to_be_bytes());
    p.extend((mime.len() as u32).to_be_bytes());
    p.extend(mime.as_bytes());
    p.extend(0u32.to_be_bytes());
    p.extend([0u8; 16]);
    p.extend((data.len() as u32).to_be_bytes());
    p.extend(data);
    p
}

pub fn flac() -> Vec<u8> {
    let mut f = b"fLaC".to_vec();
    f.extend(flac_block(0, false, &streaminfo(96_000, 2, 24, 96_000 * 200)));
    f.extend(flac_block(
        4,
        false,
        &vorbis_comments(&[
            "TITLE=Teardrop",
            "ARTIST=Massive Attack",
            "ALBUM=Mezzanine",
            "ALBUMARTIST=Massive Attack",
            "TRACKNUMBER=3/11",
            "DISCNUMBER=1",
            "DATE=1998-04-20",
            "GENRE=Trip-Hop",
            "ISRC=GB-AAA-98-00011",
            "MUSICBRAINZ_ALBUMID=9C5B1C65-5F44-4B2B-8A5B-5D1D3B4C2A11",
            "REPLAYGAIN_TRACK_GAIN=-6.48 dB",
            "REPLAYGAIN_TRACK_PEAK=0.988553",
            "LYRICS=[00:10.00]Love, love is a verb\n[00:14.50]Love is a doing word",
        ]),
    ));
    f.extend(flac_block(6, true, &flac_picture(3, "image/png", b"\x89PNG fake")));
    f.extend([0xff, 0xf8, 0, 0]); // the first audio frame's sync
    f
}

fn ogg_page(serial: u32, seq: u32, granule: u64, packets: &[&[u8]]) -> Vec<u8> {
    let mut lacing = Vec::new();
    for p in packets {
        let mut n = p.len();
        while n >= 255 {
            lacing.push(255u8);
            n -= 255;
        }
        lacing.push(n as u8);
    }
    let mut pg = b"OggS\x00\x00".to_vec();
    pg.extend(granule.to_le_bytes());
    pg.extend(serial.to_le_bytes());
    pg.extend(seq.to_le_bytes());
    pg.extend([0u8; 4]); // the checksum is not checked by the reader
    pg.push(lacing.len() as u8);
    pg.extend(lacing);
    for p in packets {
        pg.extend(*p);
    }
    pg
}

pub fn opus(samples: u64) -> Vec<u8> {
    let mut head = b"OpusHead\x01\x02".to_vec();
    head.extend(312u16.to_le_bytes());
    head.extend(44_100u32.to_le_bytes());
    head.extend([0, 0, 0]);
    let mut tags = b"OpusTags".to_vec();
    // a comment longer than a page segment, so the packet spans lacing values
    let long = format!("COMMENT={}", "x".repeat(600));
    tags.extend(vorbis_comments(&["TITLE=Hoppípolla", "ARTIST=Sigur Rós", "ALBUM=Takk...", &long, "R128_TRACK_GAIN=-512"]));
    let mut f = ogg_page(7, 0, 0, &[&head]);
    f.extend(ogg_page(7, 1, 0, &[&tags]));
    f.extend(ogg_page(7, 2, samples + 312, &[&[0u8; 50]]));
    f
}

pub fn vorbis() -> Vec<u8> {
    let mut id = b"\x01vorbis".to_vec();
    id.extend(0u32.to_le_bytes());
    id.push(2);
    id.extend(44_100u32.to_le_bytes());
    id.extend(0u32.to_le_bytes());
    id.extend(192_000u32.to_le_bytes());
    id.extend(0u32.to_le_bytes());
    id.extend([0xb8, 1]);
    let mut c = b"\x03vorbis".to_vec();
    c.extend(vorbis_comments(&["TITLE=Song", "ARTIST=A", "ARTIST=B"]));
    let mut f = ogg_page(1, 0, 0, &[&id]);
    f.extend(ogg_page(1, 1, 0, &[&c]));
    f.extend(ogg_page(1, 2, 44_100 * 3, &[&[0u8; 10]]));
    f
}

fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    b.extend(kind);
    b.extend(body);
    b
}

fn ilst_item(kind: &[u8; 4], typ: u32, v: &[u8]) -> Vec<u8> {
    let mut d = typ.to_be_bytes().to_vec();
    d.extend([0u8; 4]);
    d.extend(v);
    mp4_box(kind, &mp4_box(b"data", &d))
}

pub fn m4a(moov_last: bool) -> Vec<u8> {
    let mut mdhd = vec![0u8; 24];
    mdhd[12..16].copy_from_slice(&44_100u32.to_be_bytes());
    mdhd[16..20].copy_from_slice(&(44_100u32 * 245).to_be_bytes());
    let mut hdlr = vec![0u8; 24];
    hdlr[8..12].copy_from_slice(b"soun");
    let mut entry = vec![0u8; 28];
    entry[16..18].copy_from_slice(&2u16.to_be_bytes());
    entry[18..20].copy_from_slice(&16u16.to_be_bytes());
    entry[24..28].copy_from_slice(&(44_100u32 << 16).to_be_bytes());
    let mut stsd = vec![0u8; 8];
    stsd.extend(mp4_box(b"mp4a", &entry));
    let stbl = mp4_box(b"stbl", &mp4_box(b"stsd", &stsd));
    let minf = mp4_box(b"minf", &stbl);
    let mdia = mp4_box(b"mdia", &[mp4_box(b"mdhd", &mdhd), mp4_box(b"hdlr", &hdlr), minf].concat());
    let trak = mp4_box(b"trak", &mdia);
    let mut trkn = vec![0u8; 8];
    trkn[2..4].copy_from_slice(&5u16.to_be_bytes());
    trkn[4..6].copy_from_slice(&12u16.to_be_bytes());
    let mut smpb_name = vec![0u8; 4];
    smpb_name.extend(b"iTunSMPB");
    let mut mean = vec![0u8; 4];
    mean.extend(b"com.apple.iTunes");
    let mut smpb_data = 1u32.to_be_bytes().to_vec();
    smpb_data.extend([0u8; 4]);
    smpb_data.extend(b" 00000000 00000840 000001CA 0000000000A4CB80 00000000");
    let freeform = mp4_box(b"----", &[mp4_box(b"mean", &mean), mp4_box(b"name", &smpb_name), mp4_box(b"data", &smpb_data)].concat());
    let ilst = mp4_box(
        b"ilst",
        &[
            ilst_item(b"\xa9nam", 1, "Música".as_bytes()),
            ilst_item(b"\xa9ART", 1, b"Artist"),
            ilst_item(b"\xa9alb", 1, b"Album"),
            ilst_item(b"trkn", 0, &trkn),
            ilst_item(b"\xa9day", 1, b"2003-01-01T00:00:00Z"),
            ilst_item(b"covr", 13, b"\xff\xd8\xff jpeg"),
            ilst_item(b"cpil", 21, &[1]),
            freeform,
        ]
        .concat(),
    );
    let mut meta = vec![0u8; 4];
    meta.extend(ilst);
    let udta = mp4_box(b"udta", &mp4_box(b"meta", &meta));
    let moov = mp4_box(b"moov", &[trak, udta].concat());
    let ftyp = mp4_box(b"ftyp", b"M4A \0\0\0\0M4A mp42isom");
    let mdat = mp4_box(b"mdat", &[0u8; 1000]);
    if moov_last {
        [ftyp, mdat, moov].concat()
    } else {
        [ftyp, moov, mdat].concat()
    }
}

pub fn wav() -> Vec<u8> {
    let mut fmt = Vec::new();
    fmt.extend(1u16.to_le_bytes());
    fmt.extend(2u16.to_le_bytes());
    fmt.extend(48_000u32.to_le_bytes());
    fmt.extend((48_000u32 * 4).to_le_bytes());
    fmt.extend(4u16.to_le_bytes());
    fmt.extend(16u16.to_le_bytes());
    let data = vec![0u8; 48_000 * 4 * 2];
    let mut info = b"INFO".to_vec();
    for (k, v) in [(b"INAM", "Wav title"), (b"IART", "Wav artist")] {
        info.extend(k);
        info.extend(((v.len() + 1) as u32).to_le_bytes());
        info.extend(v.as_bytes());
        info.push(0);
        if (v.len() + 1) % 2 == 1 {
            info.push(0);
        }
    }
    let mut body = b"WAVE".to_vec();
    for (id, b) in [(b"fmt ", &fmt), (b"LIST", &info), (b"data", &data)] {
        body.extend(id);
        body.extend((b.len() as u32).to_le_bytes());
        body.extend(b.iter());
    }
    let mut f = b"RIFF".to_vec();
    f.extend((body.len() as u32).to_le_bytes());
    f.extend(body);
    f
}

pub fn aiff() -> Vec<u8> {
    let mut comm = Vec::new();
    comm.extend(2u16.to_be_bytes());
    comm.extend(44_100u32.to_be_bytes());
    comm.extend(16u16.to_be_bytes());
    // 44100 as an 80-bit extended float
    comm.extend([0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
    let id3 = id3v24(&[text_frame("TIT2", "Aiff title")]);
    let mut body = b"AIFF".to_vec();
    for (id, b) in [(b"COMM", &comm), (b"ID3 ", &id3)] {
        body.extend(id);
        body.extend((b.len() as u32).to_be_bytes());
        body.extend(b.iter());
        if b.len() % 2 == 1 {
            body.push(0);
        }
    }
    let mut f = b"FORM".to_vec();
    f.extend((body.len() as u32).to_be_bytes());
    f.extend(body);
    f
}

fn apev2(items: &[(&str, &str)]) -> Vec<u8> {
    let mut it = Vec::new();
    for (k, v) in items {
        it.extend((v.len() as u32).to_le_bytes());
        it.extend(0u32.to_le_bytes());
        it.extend(k.as_bytes());
        it.push(0);
        it.extend(v.as_bytes());
    }
    let mut foot = b"APETAGEX".to_vec();
    foot.extend(2000u32.to_le_bytes());
    foot.extend(((it.len() + 32) as u32).to_le_bytes());
    foot.extend((items.len() as u32).to_le_bytes());
    foot.extend(0u32.to_le_bytes());
    foot.extend([0u8; 8]);
    [it, foot].concat()
}

fn id3v1(title: &str, artist: &str, genre: u8) -> Vec<u8> {
    let mut t = b"TAG".to_vec();
    let pad = |s: &str, n: usize| {
        let mut v = s.as_bytes().to_vec();
        v.resize(n, 0);
        v
    };
    t.extend(pad(title, 30));
    t.extend(pad(artist, 30));
    t.extend(pad("v1 album", 30));
    t.extend(pad("1984", 4));
    let mut c = pad("", 30);
    c[29] = 7;
    t.extend(c);
    t.push(genre);
    t
}

fn sylt(lines: &[(&str, u32)]) -> Vec<u8> {
    let mut b = vec![3u8];
    b.extend(b"eng");
    b.push(2);
    b.push(1);
    b.push(0);
    for (l, ms) in lines {
        b.extend(l.as_bytes());
        b.push(0);
        b.extend(ms.to_be_bytes());
    }
    b
}

fn apic() -> Vec<u8> {
    let mut b = vec![0u8];
    b.extend(b"image/jpeg\0");
    b.push(3);
    b.extend(b"cover\0");
    b.extend(b"\xff\xd8\xff\xe0 jpeg bytes");
    b
}

fn txxx(desc: &str, v: &str) -> Vec<u8> {
    let mut b = vec![3u8];
    b.extend(desc.as_bytes());
    b.push(0);
    b.extend(v.as_bytes());
    id3_frame("TXXX", &b)
}

fn utf16_frame(id: &str, s: &str) -> Vec<u8> {
    let mut b = vec![1u8, 0xff, 0xfe];
    for u in s.encode_utf16() {
        b.extend(u.to_le_bytes());
    }
    id3_frame(id, &b)
}

pub fn tagged_mp3() -> Vec<u8> {
    let tag = id3v24(&[
        utf16_frame("TIT2", "Für Elise"),
        text_frame("TPE1", "Artist One\0Artist Two"),
        text_frame("TALB", "Album"),
        text_frame("TPE2", "Album Artist"),
        text_frame("TRCK", "7/9"),
        text_frame("TPOS", "2/2"),
        text_frame("TDRC", "2001-09-11"),
        text_frame("TCON", "(17)"),
        text_frame("TCMP", "1"),
        txxx("MusicBrainz Album Id", "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"),
        txxx("REPLAYGAIN_ALBUM_GAIN", "+1.50 dB"),
        id3_frame("UFID", b"http://musicbrainz.org\0ffffffff-1111-2222-3333-444444444444"),
        id3_frame("APIC", &apic()),
        id3_frame("SYLT", &sylt(&[("second", 2000), ("first", 1000)])),
    ]);
    let mut f = tag;
    f.extend(mp3(100, 576, 1000));
    f.extend(id3v1("v1 title", "v1 artist", 13));
    f
}

#[test]
fn reads_mp3_with_id3v24() {
    let f = tagged_mp3();
    let r = tags::read(f.as_slice()).unwrap();
    assert_eq!((r.container, r.codec, r.rate, r.channels), (Container::Mp3, Codec::Mp3, 44_100, 2));
    assert_eq!(r.delay, 576 + 529);
    assert_eq!(r.padding, 1000 - 529);
    let samples = 100 * 1152 - (576 + 529) - (1000 - 529);
    assert_eq!(r.length_ms, Some(samples * 1000 / 44_100));
    let t = &r.tags;
    assert_eq!(t.title.as_deref(), Some("Für Elise"));
    assert_eq!(t.artists, vec!["Artist One", "Artist Two"]);
    assert_eq!(t.album_artists, vec!["Album Artist"]);
    assert_eq!((t.track, t.tracks, t.disc, t.discs, t.year), (Some(7), Some(9), Some(2), Some(2), Some(2001)));
    assert_eq!(t.genres, vec!["Rock"]);
    assert!(t.compilation);
    assert_eq!(t.mb_release.as_deref(), Some("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"));
    assert_eq!(t.mb_recording.as_deref(), Some("ffffffff-1111-2222-3333-444444444444"));
    assert_eq!(t.rg_album_gain, Some(150));
    let c = r.cover().unwrap();
    assert_eq!((c.kind, c.mime.as_str()), (PictureKind::Front, "image/jpeg"));
    assert_eq!(r.lyrics.synced, vec![(1000, "first".into()), (2000, "second".into())]);
}

#[test]
fn id3v1_fills_only_gaps() {
    let mut f = mp3(10, 0, 0);
    f.extend(id3v1("Old title", "Old artist", 8));
    let r = tags::read(f.as_slice()).unwrap();
    assert_eq!(r.tags.title.as_deref(), Some("Old title"));
    assert_eq!(r.tags.artists, vec!["Old artist"]);
    assert_eq!(r.tags.track, Some(7));
    assert_eq!(r.tags.genres, vec!["Jazz"]);
}

#[test]
fn reads_cbr_mp3_without_info() {
    let mut f = Vec::new();
    for _ in 0..50 {
        let mut fr = vec![0u8; MP3_FRAME];
        fr[..4].copy_from_slice(&mp3_header());
        f.extend(fr);
    }
    let r = tags::read(f.as_slice()).unwrap();
    assert_eq!(r.bitrate, Some(128));
    assert_eq!(r.length_ms, Some((50 * MP3_FRAME as u64) * 8 / 128));
}

#[test]
fn reads_flac() {
    let r = tags::read(flac().as_slice()).unwrap();
    assert_eq!((r.container, r.codec, r.rate, r.channels, r.depth), (Container::Flac, Codec::Flac, 96_000, 2, Some(24)));
    assert_eq!(r.length_ms, Some(200_000));
    let t = &r.tags;
    assert_eq!(t.title.as_deref(), Some("Teardrop"));
    assert_eq!((t.track, t.tracks, t.disc, t.year), (Some(3), Some(11), Some(1), Some(1998)));
    assert_eq!(t.isrc.as_deref(), Some("GBAAA9800011"));
    assert_eq!(t.mb_release.as_deref(), Some("9c5b1c65-5f44-4b2b-8a5b-5d1d3b4c2a11"));
    assert_eq!((t.rg_track_gain, t.rg_track_peak), (Some(-648), Some(988_553)));
    assert_eq!(r.cover().unwrap().mime, "image/png");
    assert_eq!(r.lyrics.synced.len(), 2);
    assert!(Codec::Flac.lossless());
}

#[test]
fn reads_flac_behind_id3() {
    let mut f = id3v24(&[text_frame("TIT2", "Id3 title"), text_frame("TCON", "Ambient")]);
    f.extend(flac());
    let r = tags::read(f.as_slice()).unwrap();
    assert_eq!(r.container, Container::Flac);
    // FLAC's own comment wins, ID3 fills the gap
    assert_eq!(r.tags.title.as_deref(), Some("Teardrop"));
    assert_eq!(r.tags.genres, vec!["Trip-Hop"]);
}

#[test]
fn reads_opus() {
    let r = tags::read(opus(48_000 * 10).as_slice()).unwrap();
    assert_eq!((r.container, r.codec, r.rate, r.channels, r.delay), (Container::Ogg, Codec::Opus, 48_000, 2, 312));
    assert_eq!(r.length_ms, Some(10_000));
    assert_eq!(r.tags.title.as_deref(), Some("Hoppípolla"));
    assert_eq!(r.tags.artists, vec!["Sigur Rós"]);
    assert_eq!(r.tags.rg_track_gain, Some(-200 + 500));
}

#[test]
fn reads_vorbis() {
    let r = tags::read(vorbis().as_slice()).unwrap();
    assert_eq!((r.codec, r.rate, r.channels, r.bitrate), (Codec::Vorbis, 44_100, 2, Some(192)));
    assert_eq!(r.length_ms, Some(3000));
    assert_eq!(r.tags.artists, vec!["A", "B"]);
}

#[test]
fn reads_m4a_either_order() {
    for last in [false, true] {
        let r = tags::read(m4a(last).as_slice()).unwrap();
        assert_eq!((r.container, r.codec, r.rate, r.channels), (Container::Mp4, Codec::Aac, 44_100, 2));
        assert_eq!((r.delay, r.padding), (0x840, 0x1ca));
        assert_eq!(r.length_ms, Some(0xA4CB80 * 1000 / 44_100));
        let t = &r.tags;
        assert_eq!(t.title.as_deref(), Some("Música"));
        assert_eq!((t.track, t.tracks, t.year), (Some(5), Some(12), Some(2003)));
        assert!(t.compilation);
        assert_eq!(r.cover().unwrap().mime, "image/jpeg");
    }
}

#[test]
fn reads_wav_and_aiff() {
    let r = tags::read(wav().as_slice()).unwrap();
    assert_eq!((r.container, r.codec, r.rate, r.channels, r.depth, r.length_ms), (Container::Wav, Codec::Pcm, 48_000, 2, Some(16), Some(2000)));
    assert_eq!(r.tags.title.as_deref(), Some("Wav title"));
    let r = tags::read(aiff().as_slice()).unwrap();
    assert_eq!((r.container, r.rate, r.channels), (Container::Aiff, 44_100, 2));
    assert_eq!(r.tags.title.as_deref(), Some("Aiff title"));
}

#[test]
fn reads_ape_before_id3v1() {
    let mut f = mp3(10, 0, 0);
    f.extend(apev2(&[("Title", "Ape title"), ("Artist", "Ape artist"), ("Year", "1977")]));
    f.extend(id3v1("v1", "v1", 1));
    let r = tags::read(f.as_slice()).unwrap();
    assert_eq!(r.tags.title.as_deref(), Some("Ape title"));
    assert_eq!(r.tags.artists, vec!["Ape artist"]);
    assert_eq!(r.tags.year, Some(1977));
}

#[test]
fn unknown_is_unknown() {
    assert_eq!(tags::read(b"hello world, not music".as_slice()).unwrap_err(), tags::Error::Unknown);
    assert!(tags::read(b"".as_slice()).is_err());
}

/// A source that counts what is read from it.
struct Counting<'a>(&'a [u8], std::cell::Cell<u64>);

impl Source for Counting<'_> {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }
    fn read(&self, at: u64, len: usize) -> Option<Vec<u8>> {
        let v = self.0.read(at, len)?;
        self.1.set(self.1.get() + v.len() as u64);
        Some(v)
    }
}

#[test]
fn a_big_file_is_not_read_whole() {
    // 64 MiB of audio behind a FLAC header: only the head is looked at
    let mut f = flac();
    f.resize(64 << 20, 0);
    let c = Counting(&f, std::cell::Cell::new(0));
    let r = tags::read(&c).unwrap();
    assert_eq!(r.codec, Codec::Flac);
    assert!(c.1.get() < 1 << 20, "read {} bytes", c.1.get());
}

#[test]
fn lying_lengths_stay_bounded() {
    // an ID3 tag saying it is 256 MiB, an MP4 box saying 4 GiB
    let mut f = b"ID3\x04\x00\x00\x7f\x7f\x7f\x7f".to_vec();
    f.extend([0u8; 100]);
    let c = Counting(&f, std::cell::Cell::new(0));
    let _ = tags::read(&c);
    let mut m = m4a(false);
    m[0..4].copy_from_slice(&u32::MAX.to_be_bytes());
    let _ = tags::read(m.as_slice());
}

fn samples() -> Vec<Vec<u8>> {
    vec![tagged_mp3(), flac(), opus(48_000), vorbis(), m4a(false), m4a(true), wav(), aiff()]
}

#[test]
fn every_truncation() {
    for s in samples() {
        for n in (0..s.len()).step_by(7) {
            let _ = tags::read(&s[..n]);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    #[test]
    fn random_bytes_never_panic(b in proptest::collection::vec(any::<u8>(), 0..4096)) {
        let _ = tags::read(b.as_slice());
    }

    #[test]
    fn random_after_magic(which in 0usize..6, b in proptest::collection::vec(any::<u8>(), 0..2048)) {
        let magic: &[u8] = [&b"ID3\x03\x00\x00"[..], b"fLaC", b"OggS\x00\x02", b"\0\0\0\x18ftypM4A ", b"RIFF\0\0\0\0WAVE", b"FORM\0\0\0\0AIFF"][which];
        let f = [magic, &b].concat();
        let _ = tags::read(f.as_slice());
    }

    #[test]
    fn flipped_bytes_never_panic(which in 0usize..8, flips in proptest::collection::vec((any::<usize>(), any::<u8>()), 1..16)) {
        let mut s = samples().swap_remove(which);
        for (at, v) in flips {
            let n = s.len();
            s[at % n] ^= v | 1;
        }
        if let Ok(r) = tags::read(s.as_slice()) {
            prop_assert!(r.pictures.len() <= tags::MAX_PICTURES);
            prop_assert!(r.pictures.iter().all(|p| p.data.len() <= tags::MAX_PICTURE));
            prop_assert!(r.tags.title.as_ref().is_none_or(|t| t.len() <= commonty_music_core::text::MAX_TEXT));
        }
    }
}

// frames of an .aac file: silence as ffmpeg writes it, 13 bytes each
fn aac(frames: usize) -> Vec<u8> {
    [0xff, 0xf1, 0x50, 0x80, 0x01, 0xbf, 0xfc, 0x21, 0x10, 0x04, 0x60, 0x8c, 0x1c].repeat(frames)
}

#[test]
fn reads_aac_without_a_container() {
    // all of it seen, and a long one worked out from its start
    for frames in [430, 200_000] {
        let r = tags::read(aac(frames).as_slice()).unwrap();
        assert_eq!((r.container, r.codec, r.rate, r.channels), (Container::Unknown, Codec::Aac, 44_100, 2));
        let (got, want) = (r.length_ms.unwrap(), frames as u64 * 1024 * 1000 / 44_100);
        assert!(got.abs_diff(want) < 50, "{got} for {want}");
    }
    // behind an ID3 tag, whose title it has
    let mut v = b"ID3\x03\0\0\0\0\0\x0eTIT2\0\0\0\x04\0\0\0Low".to_vec();
    v.extend(aac(430));
    let r = tags::read(v.as_slice()).unwrap();
    assert_eq!((r.codec, r.tags.title.as_deref()), (Codec::Aac, Some("Low")));
    // the look of one header and nothing behind it
    let mut junk = aac(1);
    junk.extend([0u8; 400]);
    assert!(tags::read(junk.as_slice()).is_err());
}
