use commonty_movies_convert::plan::{args, Encoder, Target};
use commonty_movies_convert::segments::{Piece, Segments};

fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = ((8 + body.len()) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(kind);
    v.extend_from_slice(body);
    v
}

#[test]
fn cuts_init_and_segments() {
    let stream = [bx(b"ftyp", b"isom"), bx(b"moov", &[1; 20]), bx(b"moof", &[2; 10]), bx(b"mdat", &[3; 30]), bx(b"free", &[]), bx(b"moof", &[4; 10]), bx(b"mdat", &[5; 5]), bx(b"mfra", &[0; 4])].concat();
    let mut s = Segments::new(std::io::Cursor::new(stream));
    let Some(Piece::Init(init)) = s.next_piece().unwrap() else { panic!("init first") };
    assert_eq!(init.len(), 12 + 28);
    let Some(Piece::Media(m)) = s.next_piece().unwrap() else { panic!() };
    assert_eq!(m.len(), 18 + 38);
    assert!(matches!(s.next_piece().unwrap(), Some(Piece::Media(m)) if m.len() == 18 + 13));
    assert_eq!(s.next_piece().unwrap(), None);
}

#[test]
fn refuses_what_is_not_fmp4() {
    let mut s = Segments::new(std::io::Cursor::new(vec![0, 0, 0, 2, b'x', b'x', b'x', b'x']));
    assert!(s.next_piece().is_err());
    let mut cut = Segments::new(std::io::Cursor::new(bx(b"moov", &[1; 20])[..10].to_vec()));
    assert!(cut.next_piece().is_err());
}

#[test]
fn plans_for_link_and_hardware() {
    assert_eq!(Target::for_link(20_000).height, 1080);
    assert_eq!(Target::for_link(3000).height, 720);
    assert_eq!(Target::for_link(1000), Target { height: 480, kbps: 608 });
    let a = args("pipe:0", Encoder::Software, Target::COPY, 61.5, None, None);
    let s = a.join(" ");
    assert!(s.contains("-ss 61.500 -i pipe:0"));
    assert!(s.contains("-c:v libx264"));
    assert!(s.contains("frag_keyframe+empty_moov+default_base_moof"));
    assert!(s.ends_with("pipe:1"));
    let v = args("pipe:0", Encoder::Vaapi, Target::COPY, 0.0, Some(1), Some(0)).join(" ");
    assert!(v.contains("-vaapi_device") && v.contains("h264_vaapi") && v.contains("overlay") && v.contains("0:a:1?") && !v.contains("-ss"));
}

// the real thing, where ffmpeg is on the path: a sample made, converted,
// and cut into an init segment and media segments
#[test]
fn ffmpeg_output_cuts_into_segments() {
    let src = std::env::temp_dir().join(format!("movies-convert-{}.mkv", std::process::id()));
    let made = std::process::Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x240:rate=25:duration=6",
        "-f", "lavfi", "-i", "sine=frequency=440:duration=6", "-c:v", "mpeg2video", "-c:a", "ac3", "-shortest"]).arg(&src).status();
    if !made.is_ok_and(|s| s.success()) { eprintln!("no ffmpeg here: skipped"); return; }
    // read by ranges from a session, as a converting device or box reads it
    let bytes = std::fs::read(&src).unwrap();
    let total = bytes.len() as u64;
    let s = commonty_movies_convert::serve::start("127.0.0.1".parse().unwrap(), total, "video/x-matroska",
        std::sync::Arc::new(move |at, len| Ok(bytes[at as usize..(at + len).min(total) as usize].to_vec()))).unwrap();
    let mut child = std::process::Command::new("ffmpeg").args(args(&s.url, Encoder::Software, Target::for_link(2000), 0.0, None, None))
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let mut s = Segments::new(child.stdout.take().unwrap());
    let mut kinds = Vec::new();
    while let Some(p) = s.next_piece().unwrap() { kinds.push(matches!(p, Piece::Init(_))); }
    assert!(child.wait().unwrap().success());
    std::fs::remove_file(&src).ok();
    assert!(kinds[0] && kinds[1..].iter().all(|k| !k), "init first, then media");
    assert!(kinds.len() >= 3, "six seconds in two-second segments: {kinds:?}");
}

#[test]
fn ranges_clamp() {
    use commonty_movies_convert::serve::range;
    assert_eq!(range(None, 100), Some((0, 100)));
    assert_eq!(range(Some("bytes=0-"), 1 << 40), Some((0, 1 << 40)));
    assert_eq!(range(Some("bytes=10-19"), 100), Some((10, 10)));
    assert_eq!(range(Some("bytes=90-"), 100), Some((90, 10)));
    assert_eq!(range(Some("bytes=-5"), 100), Some((95, 5)));
    assert_eq!(range(Some("bytes=100-"), 100), None);
}

#[test]
fn serves_one_address_to_one_client() {
    use commonty_movies_convert::serve::start;
    use std::io::{Read, Write};
    let data: Vec<u8> = (0..10_000u32).map(|i| i as u8).collect();
    let d = data.clone();
    let s = start("127.0.0.1".parse().unwrap(), data.len() as u64, "video/mp4", std::sync::Arc::new(move |at, len| Ok(d[at as usize..(at + len) as usize].to_vec()))).unwrap();
    let url = s.url.trim_start_matches("http://");
    let (host, path) = url.split_once('/').unwrap();
    let get = |p: &str, range: &str| {
        let mut c = std::net::TcpStream::connect(host).unwrap();
        write!(c, "GET {p} HTTP/1.1\r\nHost: x\r\nRange: {range}\r\nConnection: close\r\n\r\n").unwrap();
        let mut out = Vec::new();
        c.read_to_end(&mut out).unwrap();
        out
    };
    let ok = get(&format!("/{path}"), "bytes=100-199");
    let text = String::from_utf8_lossy(&ok);
    assert!(text.starts_with("HTTP/1.1 206") && text.contains("Content-Range: bytes 100-199/10000"));
    assert_eq!(&ok[ok.len() - 100..], &data[100..200]);
    assert!(String::from_utf8_lossy(&get("/wrong/v", "bytes=0-1")).starts_with("HTTP/1.1 404"));
    s.stop();
}
