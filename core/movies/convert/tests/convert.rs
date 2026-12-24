use commonty_movies_convert::plan::{args, Encoder, Target};
use commonty_movies_convert::segments::{Piece, Segments};
use commonty_movies_convert::serve::{start, Peer};
use std::io::{Read, Write};
use std::sync::{Arc, OnceLock};

// a session answering only the ffmpeg it starts, contained as the app runs it
fn convert(bytes: Vec<u8>, container: &str) -> (commonty_movies_convert::serve::Session, std::process::Child) {
    let total = bytes.len() as u64;
    let pid = Arc::new(OnceLock::new());
    let s = start("127.0.0.1".parse().unwrap(), total, "application/octet-stream",
        Arc::new(move |at, len| Ok(bytes[at as usize..(at + len).min(total) as usize].to_vec())), Peer::Process(pid.clone())).unwrap();
    let a = args(&s.url, container, Encoder::Software, Target::for_link(2000), 0.0, None, None).unwrap();
    let child = commonty_movies_convert::sandbox::command("ffmpeg", &a).expect("contained").stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
    pid.set(child.id()).unwrap();
    (s, child)
}

// ffmpeg is required where the check builds (Nix gives it to the tests);
// elsewhere a machine without it skips them
fn have_ffmpeg() -> bool {
    let ok = std::process::Command::new("ffmpeg").arg("-version").stdout(std::process::Stdio::null()).status().is_ok_and(|s| s.success());
    assert!(ok || std::env::var_os("NIX_BUILD_TOP").is_none(), "the check must run the ffmpeg tests: no ffmpeg on the path");
    ok
}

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
    let url = "http://127.0.0.1:9/abc/v";
    let a = args(url, "mkv", Encoder::Software, Target::COPY, 61.5, None, None).unwrap();
    let s = a.join(" ");
    assert!(s.contains("-protocol_whitelist http,tcp -multiple_requests 1 -f matroska -ss 61.500 -i http://127.0.0.1:9/abc/v"));
    assert!(s.contains("-c:v libx264"));
    assert!(s.contains("frag_keyframe+empty_moov+default_base_moof"));
    assert!(s.ends_with("pipe:1"));
    let v = args(url, "mp4", Encoder::Vaapi, Target::COPY, 0.0, Some(1), Some(0)).unwrap().join(" ");
    assert!(v.contains("-vaapi_device") && v.contains("h264_vaapi") && v.contains("overlay") && v.contains("0:a:1?") && !v.contains("-ss"));
    assert!(v.contains("overlay,scale=-2:'min(1080,ih)',format=nv12,hwupload[v] -map [v]") && !v.contains("-map 0:v:0"), "{v}");
}

// the real thing, where ffmpeg is on the path: a sample made, converted,
// and cut into an init segment and media segments
#[test]
fn ffmpeg_output_cuts_into_segments() {
    let src = std::env::temp_dir().join(format!("movies-convert-{}.mkv", std::process::id()));
    if !have_ffmpeg() { eprintln!("no ffmpeg here: skipped"); return; }
    let made = std::process::Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x240:rate=25:duration=6",
        "-f", "lavfi", "-i", "sine=frequency=440:duration=6", "-c:v", "mpeg2video", "-c:a", "ac3", "-shortest"]).arg(&src).status();
    if !made.is_ok_and(|s| s.success()) { eprintln!("no ffmpeg here: skipped"); return; }
    // read by ranges from a session, as a converting device or box reads it
    let bytes = std::fs::read(&src).unwrap();
    std::fs::remove_file(&src).ok();
    let (session, mut child) = convert(bytes, "mkv");
    let _keep = session;
    let mut s = Segments::new(child.stdout.take().unwrap());
    let mut kinds = Vec::new();
    while let Some(p) = s.next_piece().unwrap() { kinds.push(matches!(p, Piece::Init(_))); }
    assert!(child.wait().unwrap().success());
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
    let data: Vec<u8> = (0..10_000u32).map(|i| i as u8).collect();
    let d = data.clone();
    let s = start("127.0.0.1".parse().unwrap(), data.len() as u64, "video/mp4", Arc::new(move |at, len| Ok(d[at as usize..(at + len) as usize].to_vec())), Peer::FirstAddress).unwrap();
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
    // a connection it will close, it says it will (ffmpeg 8 reuses it otherwise)
    assert!(text.contains("\r\nConnection: close\r\n"), "{text}");
    assert!(String::from_utf8_lossy(&get("/wrong/v", "bytes=0-1")).starts_with("HTTP/1.1 404"));
    s.stop();
}

#[test]
fn ffmpeg_is_held_to_real_video_from_the_session() {
    let url = "http://127.0.0.1:9/abc/v";
    for bad in ["m3u8", "hls", "concat", "ffconcat", "txt", "", "image2", "data"] {
        assert!(args(url, bad, Encoder::Software, Target::COPY, 0.0, None, None).is_err(), "{bad}");
    }
    for bad in ["file:///etc/passwd", "pipe:0", "http://example.com/v", "concat:/a|/b", "http://127.0.0.10:9/v"] {
        assert!(args(bad, "mkv", Encoder::Software, Target::COPY, 0.0, None, None).is_err(), "{bad}");
    }
}

// a hostile file named as a film: a playlist and a concat list that point at
// local files; with the demuxer pinned and only http and tcp allowed,
// ffmpeg reads neither and makes nothing
#[test]
fn hostile_playlists_read_nothing() {
    if !have_ffmpeg() { eprintln!("no ffmpeg here: skipped"); return; }
    let hls = b"#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:10,\nfile:///etc/hostname\n#EXT-X-ENDLIST\n".to_vec();
    let concat = b"ffconcat version 1.0\nfile /etc/hostname\n".to_vec();
    for (bytes, as_) in [(hls.clone(), "mkv"), (hls, "mp4"), (concat.clone(), "avi"), (concat, "mpg")] {
        let (session, mut child) = convert(bytes, as_);
        let mut out = Vec::new();
        child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
        assert!(!child.wait().unwrap().success(), "a playlist named {as_} was converted");
        assert!(!out.windows(4).any(|w| w == b"mdat"), "media came out of a playlist named {as_}");
        drop(session);
    }
}

#[test]
fn oversized_and_endless_requests_are_cut_off() {
    let s = start("127.0.0.1".parse().unwrap(), 100, "video/mp4", Arc::new(|_, len| Ok(vec![0; len as usize])), Peer::FirstAddress).unwrap();
    let url = s.url.trim_start_matches("http://");
    let (host, path) = url.split_once('/').unwrap();
    let send = |req: Vec<u8>| {
        let mut c = std::net::TcpStream::connect(host).unwrap();
        let _ = c.write_all(&req);
        let mut out = Vec::new();
        let _ = c.read_to_end(&mut out);
        String::from_utf8_lossy(&out).to_string()
    };
    let long = format!("GET /{path}?{} HTTP/1.1\r\n\r\n", "a".repeat(9000));
    assert!(!send(long.into_bytes()).contains("206"));
    let many = format!("GET /{path} HTTP/1.1\r\n{}\r\n", "X-A: b\r\n".repeat(100));
    assert!(!send(many.into_bytes()).contains("206"));
    let big_header = format!("GET /{path} HTTP/1.1\r\nX-A: {}\r\n\r\n", "b".repeat(9000));
    assert!(!send(big_header.into_bytes()).contains("206"));
    // and a fair request still works
    assert!(send(format!("GET /{path} HTTP/1.1\r\nConnection: close\r\n\r\n").into_bytes()).starts_with("HTTP/1.1 206"));
}

#[cfg(target_os = "linux")]
#[test]
fn a_process_session_refuses_other_processes() {
    let pid = Arc::new(OnceLock::new());
    let s = start("127.0.0.1".parse().unwrap(), 100, "video/mp4", Arc::new(|_, len| Ok(vec![0; len as usize])), Peer::Process(pid.clone())).unwrap();
    // another process owns the session: a child of this test, which holds
    // none of this test's sockets
    let mut other = std::process::Command::new("sleep").arg("5").spawn().unwrap();
    pid.set(other.id()).unwrap();
    let url = s.url.trim_start_matches("http://");
    let (host, path) = url.split_once('/').unwrap();
    let mut c = std::net::TcpStream::connect(host).unwrap();
    write!(c, "GET /{path} HTTP/1.1\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = Vec::new();
    let _ = c.read_to_end(&mut out);
    let _ = other.kill();
    let _ = other.wait();
    assert!(out.is_empty(), "answered a process outside the session");
    // this test's own process is answered
    let pid2 = Arc::new(OnceLock::new());
    let s2 = start("127.0.0.1".parse().unwrap(), 100, "video/mp4", Arc::new(|_, len| Ok(vec![0; len as usize])), Peer::Process(pid2.clone())).unwrap();
    pid2.set(std::process::id()).unwrap();
    let url = s2.url.trim_start_matches("http://");
    let (host, path) = url.split_once('/').unwrap();
    let mut c = std::net::TcpStream::connect(host).unwrap();
    write!(c, "GET /{path} HTTP/1.1\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = Vec::new();
    c.read_to_end(&mut out).unwrap();
    assert!(String::from_utf8_lossy(&out).starts_with("HTTP/1.1 206"));
}

#[test]
fn an_order_round_trips_and_refuses_damage() {
    use commonty_movies_convert::order::Order;
    let o = Order { to: [1; 32], owner: [2; 32], device: [3; 32], at: 1_700_000_000, nonce: [4; 16], container: "mkv".into(),
        from_ms: 61_500, height: 720, kbps: 2500, copy: 3, burn: 2, skip: 64, total: 1 << 30, file: vec![9; 1000] };
    let wire = o.encode(&[7; 64]);
    let (back, sig) = Order::decode(&wire).unwrap();
    assert_eq!((back, sig), (o.clone(), [7; 64]));
    // every cut and every extra byte refused, never a panic
    for n in 0..wire.len() { assert!(Order::decode(&wire[..n]).is_err(), "cut at {n}"); }
    assert!(Order::decode(&[wire.clone(), vec![0]].concat()).is_err());
    // what is signed names every field
    let mut other = o.clone();
    other.from_ms += 1;
    assert_ne!(other.signed_bytes(), o.signed_bytes());
    let mut other = o.clone();
    other.file[999] = 0;
    assert_ne!(other.signed_bytes(), o.signed_bytes());
    let wild = Order { height: 99_999, kbps: 1, ..o };
    assert_eq!((wild.target().height, wild.target().kbps), (1080, 300));
}

#[test]
fn frames_are_bounded() {
    use commonty_movies_convert::order::{read_frame, write_frame, Kind, MOST_FRAME};
    let mut b = Vec::new();
    write_frame(&mut b, Kind::Piece, b"abc").unwrap();
    write_frame(&mut b, Kind::End, b"").unwrap();
    let mut r = std::io::Cursor::new(b.clone());
    assert_eq!(read_frame(&mut r).unwrap(), Some((Kind::Piece, b"abc".to_vec())));
    assert_eq!(read_frame(&mut r).unwrap(), Some((Kind::End, vec![])));
    assert_eq!(read_frame(&mut r).unwrap(), None);
    assert!(read_frame(&mut std::io::Cursor::new(&b[..6])).is_err(), "cut short");
    let mut huge = vec![Kind::Piece as u8];
    huge.extend_from_slice(&((MOST_FRAME + 1) as u32).to_be_bytes());
    assert!(read_frame(&mut std::io::Cursor::new(huge)).is_err(), "never sized past the bound");
    assert!(read_frame(&mut std::io::Cursor::new(vec![99, 0, 0, 0, 0])).is_err(), "not a kind");
    assert!(write_frame(&mut Vec::new(), Kind::Piece, &vec![0; MOST_FRAME + 1]).is_err());
}

// the converter service as the piece server drives it: Start, ranges
// answered from the bytes, pieces back, End; and a piece server that goes
// away stops ffmpeg
#[cfg(unix)]
#[test]
fn the_service_converts_what_it_is_given_by_range() {
    use commonty_movies_convert::order::{self, read_frame, write_frame, Kind, Start};
    if !have_ffmpeg() { eprintln!("no ffmpeg here: skipped"); return; }
    let src = std::env::temp_dir().join(format!("movies-daemon-{}.mkv", std::process::id()));
    let made = std::process::Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x240:rate=25:duration=6",
        "-f", "lavfi", "-i", "sine=frequency=440:duration=6", "-c:v", "mpeg2video", "-c:a", "ac3", "-shortest"]).arg(&src).status();
    if !made.is_ok_and(|s| s.success()) { eprintln!("no ffmpeg here: skipped"); return; }
    let bytes = std::fs::read(&src).unwrap();
    std::fs::remove_file(&src).ok();
    let (box_side, service) = std::os::unix::net::UnixStream::pair().unwrap();
    let t = std::thread::spawn(move || commonty_movies_convert::daemon::serve_one(service, "ffmpeg", Encoder::Software, None));
    let mut w = box_side.try_clone().unwrap();
    let mut r = std::io::BufReader::new(box_side);
    write_frame(&mut w, Kind::Start, &Start { container: "mkv".into(), from_ms: 0, height: 480, kbps: 800, total: bytes.len() as u64, copy: 0, burn: 255 }.encode()).unwrap();
    let (mut pieces, mut asked, mut ended) = (0, 0, false);
    while let Some((k, b)) = read_frame(&mut r).unwrap() {
        match k {
            Kind::Range => {
                let (id, at, len) = order::parse_range(&b).unwrap();
                assert!(len <= order::MOST_RANGE && at < bytes.len() as u64);
                asked += 1;
                let end = (at + len).min(bytes.len() as u64) as usize;
                write_frame(&mut w, Kind::Bytes, &order::with_id(id, &bytes[at as usize..end])).unwrap();
            }
            Kind::Piece => pieces += 1,
            Kind::End => { ended = true; break; }
            k => panic!("{k:?}: {}", String::from_utf8_lossy(&b)),
        }
    }
    assert!(ended && asked > 0 && pieces >= 3, "asked {asked}, pieces {pieces}");
    t.join().unwrap().unwrap();
    // a refused range ends it with Fail, not a hang
    let (box_side, service) = std::os::unix::net::UnixStream::pair().unwrap();
    let t = std::thread::spawn(move || commonty_movies_convert::daemon::serve_one(service, "ffmpeg", Encoder::Software, None));
    let mut w = box_side.try_clone().unwrap();
    let mut r = std::io::BufReader::new(box_side);
    write_frame(&mut w, Kind::Start, &Start { container: "mkv".into(), from_ms: 0, height: 480, kbps: 800, total: 1 << 20, copy: 0, burn: 255 }.encode()).unwrap();
    let mut last = None;
    while let Some((k, b)) = read_frame(&mut r).unwrap() {
        match k {
            Kind::Range => { let (id, ..) = order::parse_range(&b).unwrap(); write_frame(&mut w, Kind::RangeFailed, &order::with_id(id, b"gone")).unwrap(); }
            Kind::End | Kind::Fail => { last = Some(k); break; }
            _ => {}
        }
    }
    assert_eq!(last, Some(Kind::Fail));
    assert!(t.join().unwrap().is_err());
    // the app stops waiting after the first piece (it plays from
    // elsewhere): the box says so, not "failed to fill whole buffer" as if
    // its conversion had failed
    let (box_side, service) = std::os::unix::net::UnixStream::pair().unwrap();
    let t = std::thread::spawn(move || commonty_movies_convert::daemon::serve_one(service, "ffmpeg", Encoder::Software, None));
    let mut w = box_side.try_clone().unwrap();
    let mut r = std::io::BufReader::new(box_side.try_clone().unwrap());
    write_frame(&mut w, Kind::Start, &Start { container: "mkv".into(), from_ms: 0, height: 480, kbps: 800, total: bytes.len() as u64, copy: 0, burn: 255 }.encode()).unwrap();
    while let Some((k, b)) = read_frame(&mut r).unwrap() {
        match k {
            Kind::Range => {
                let (id, at, len) = order::parse_range(&b).unwrap();
                let end = (at + len).min(bytes.len() as u64) as usize;
                write_frame(&mut w, Kind::Bytes, &order::with_id(id, &bytes[at as usize..end])).unwrap();
            }
            Kind::Piece => break,
            k => panic!("{k:?}"),
        }
    }
    box_side.shutdown(std::net::Shutdown::Both).unwrap();
    let why = t.join().unwrap().unwrap_err();
    assert!(why.starts_with("the app stopped waiting"), "{why}");
    // no Start: refused
    let (box_side, service) = std::os::unix::net::UnixStream::pair().unwrap();
    drop(box_side);
    assert!(commonty_movies_convert::daemon::serve_one(service, "ffmpeg", Encoder::Software, None).is_err());
}

// what import reads of files ffmpeg wrote: the length and every track's
// codec as MediaSource names it
#[test]
fn import_reads_what_real_files_hold() {
    use commonty_movies_core::probe::{mime, probe};
    if !have_ffmpeg() { eprintln!("no ffmpeg here: skipped"); return; }
    let dir = std::env::temp_dir().join(format!("movies-probe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, extra) in [("a.mp4", vec!["-movflags", "+faststart"]), ("b.mp4", vec![]), ("c.mkv", vec!["-metadata:s:a:0", "language=fre"]), ("d.webm", vec![])] {
        let out = dir.join(name);
        let webm = name.ends_with("webm");
        let (v, a) = if webm { ("libvpx-vp9", "libopus") } else { ("libx264", "aac") };
        let mut args = vec!["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x240:rate=25:duration=3",
            "-f", "lavfi", "-i", "sine=frequency=440:duration=3", "-c:v", v, "-c:a", a, "-shortest"];
        if !webm { args.extend(["-pix_fmt", "yuv420p", "-profile:v", "high"]); }
        args.extend(extra.iter().copied());
        let made = std::process::Command::new("ffmpeg").args(&args).arg(&out).status();
        if !made.is_ok_and(|s| s.success()) { eprintln!("{name}: this ffmpeg cannot make it: skipped"); continue; }
        let bytes = std::fs::read(&out).unwrap();
        let p = probe(name.rsplit('.').next().unwrap(), &bytes).unwrap_or_else(|| panic!("{name} not read"));
        assert!((2900..=3200).contains(&p.duration_ms), "{name}: {}", p.duration_ms);
        let video = p.tracks.iter().find(|t| t.kind == "video").unwrap();
        assert_eq!((video.width, video.height), (320, 240), "{name}");
        let audio = p.tracks.iter().find(|t| t.kind == "audio").unwrap();
        if webm {
            assert!(video.codec.starts_with("vp09") && audio.codec == "opus", "{name}: {:?}", p.tracks);
        } else {
            assert!(video.codec.starts_with("avc1.64"), "{name}: {}", video.codec);
            assert_eq!(audio.codec, "mp4a.40.2", "{name}");
            assert!(mime(&p.tracks, false).is_some());
        }
        if name == "c.mkv" { assert_eq!(audio.language, "fre"); }
    }
    std::fs::remove_dir_all(&dir).ok();
}

// each box conversion has a user id no other running one has, given back
// when it ends; a session held to a user id answers no other's socket
#[test]
fn conversions_get_user_ids_of_their_own() {
    use commonty_movies_convert::sandbox::Uids;
    let pool = Arc::new(Uids::parse("61500-61502").unwrap());
    let (a, b, c) = (pool.take().unwrap(), pool.take().unwrap(), pool.take().unwrap());
    let mut ids = vec![a.id, b.id, c.id];
    ids.dedup();
    assert_eq!(ids, [61500, 61501, 61502]);
    assert!(pool.take().is_none(), "never shared");
    drop(b);
    assert_eq!(pool.take().unwrap().id, 61501);
    for bad in ["0-10", "5", "61510-61500", "a-b"] { assert!(Uids::parse(bad).is_none(), "{bad}"); }
}

#[cfg(target_os = "linux")]
#[test]
fn a_uid_session_answers_only_that_uid() {
    let me = unsafe { libc::getuid() };
    for (uid, answered) in [(me, true), (me + 1, false)] {
        let s = start("127.0.0.1".parse().unwrap(), 10, "video/mp4", Arc::new(|_, _| Ok(vec![1; 10])), Peer::Uid(uid)).unwrap();
        let addr = s.url.trim_start_matches("http://").split('/').next().unwrap().to_string();
        let mut c = std::net::TcpStream::connect(&addr).unwrap();
        c.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let path = &s.url[s.url.find(&addr).unwrap() + addr.len()..];
        write!(c, "GET {path} HTTP/1.1\r\nRange: bytes=0-9\r\nConnection: close\r\n\r\n").unwrap();
        let mut got = Vec::new();
        let _ = c.read_to_end(&mut got);
        assert_eq!(got.starts_with(b"HTTP/1.1 206"), answered, "uid {uid}");
    }
}

// what a box conversion's ffmpeg is held to, where this test may change ids
// (as root, as in the box's VM tests): another conversion's user id, so not
// its process, files or memory; no groups; no privilege back
#[cfg(target_os = "linux")]
#[test]
fn a_box_conversion_runs_as_its_own_user() {
    if unsafe { libc::geteuid() } != 0 { eprintln!("not root here: skipped"); return; }
    let out = commonty_movies_convert::sandbox::as_user("/bin/sh", &["-c".into(), "id -u; id -G; cat /proc/1/environ >/dev/null 2>&1 && echo read || echo refused; grep -E '^Cap(Inh|Prm|Eff|Amb)' /proc/self/status | grep -vc ':\\s*0000000000000000$'".into()], 61555, 61555)
        .output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(text.lines().collect::<Vec<_>>(), ["61555", "61555", "refused", "0"], "{text}");
}

// a Matroska file the window plays is rewrapped, not encoded again: the
// H.264 and AAC come out as they went in, in fragmented MP4, from a point
// in the film; the sound alone made AAC when only it is not played
#[test]
fn a_matroska_file_is_rewrapped_as_it_is() {
    use commonty_movies_convert::plan::{args_copying, Copy};
    if !have_ffmpeg() { eprintln!("no ffmpeg here: skipped"); return; }
    let src = std::env::temp_dir().join(format!("movies-copy-{}.mkv", std::process::id()));
    let made = std::process::Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x240:rate=25:duration=8",
        "-f", "lavfi", "-i", "sine=frequency=440:duration=8", "-c:v", "libx264", "-g", "50", "-pix_fmt", "yuv420p", "-c:a", "ac3", "-shortest"]).arg(&src).status();
    if !made.is_ok_and(|s| s.success()) { eprintln!("no ffmpeg here: skipped"); return; }
    let bytes = std::fs::read(&src).unwrap();
    std::fs::remove_file(&src).ok();
    for (copy, sound) in [(Copy { video: true, audio: true, hevc: false }, &b"ac-3"[..]), (Copy { video: true, audio: false, hevc: false }, &b"mp4a"[..])] {
        let total = bytes.len() as u64;
        let b2 = bytes.clone();
        let pid = Arc::new(OnceLock::new());
        let s = start("127.0.0.1".parse().unwrap(), total, "application/octet-stream",
            Arc::new(move |at, len| Ok(b2[at as usize..(at + len).min(total) as usize].to_vec())), Peer::Process(pid.clone())).unwrap();
        let a = args_copying(&s.url, "mkv", Encoder::Software, Target::COPY, 4.0, None, None, copy).unwrap();
        assert!(a.windows(2).any(|w| w == ["-c:v", "copy"]) && !a.iter().any(|x| x == "libx264"));
        let mut child = commonty_movies_convert::sandbox::command("ffmpeg", &a).expect("contained").stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
        pid.set(child.id()).unwrap();
        let mut seg = Segments::new(child.stdout.take().unwrap());
        let Some(Piece::Init(init)) = seg.next_piece().unwrap() else { panic!("init first") };
        assert!(init.windows(4).any(|w| w == b"avcC"), "the H.264 as it was");
        assert!(init.windows(4).any(|w| w == sound), "{:?}", String::from_utf8_lossy(sound));
        let mut media = 0;
        while let Some(p) = seg.next_piece().unwrap() { assert!(matches!(p, Piece::Media(_))); media += 1; }
        assert!(child.wait().unwrap().success());
        // from the keyframe at four seconds: four seconds in pieces of at
        // most a second
        assert!((4..=8).contains(&media), "{media}");
    }
    assert_eq!(Copy::from_byte(Copy { video: true, audio: true, hevc: true }.byte()), Copy { video: true, audio: true, hevc: true });
    assert_eq!(Copy::from_byte(6), Copy::default(), "nothing copied without the video");
}

// a film whose keyframes are ten seconds apart (Sintel's 1080p are): its
// rewrap comes a second at a time, so the first picture waits on a second
// of the film, not on the ten (12 MB) before the next keyframe
#[test]
fn a_rewrap_comes_a_second_at_a_time() {
    use commonty_movies_convert::plan::{args_copying, Copy};
    if !have_ffmpeg() { eprintln!("no ffmpeg here: skipped"); return; }
    let src = std::env::temp_dir().join(format!("movies-gop-{}.mkv", std::process::id()));
    let made = std::process::Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x240:rate=25:duration=12",
        "-f", "lavfi", "-i", "sine=frequency=440:duration=12", "-c:v", "libx264", "-g", "250", "-keyint_min", "250", "-sc_threshold", "0", "-pix_fmt", "yuv420p", "-c:a", "ac3", "-shortest"]).arg(&src).status();
    if !made.is_ok_and(|s| s.success()) { eprintln!("no ffmpeg here: skipped"); return; }
    let bytes = std::fs::read(&src).unwrap();
    std::fs::remove_file(&src).ok();
    let total = bytes.len() as u64;
    let pid = Arc::new(OnceLock::new());
    let s = start("127.0.0.1".parse().unwrap(), total, "application/octet-stream",
        Arc::new(move |at, len| Ok(bytes[at as usize..(at + len).min(total) as usize].to_vec())), Peer::Process(pid.clone())).unwrap();
    let a = args_copying(&s.url, "mkv", Encoder::Software, Target::COPY, 0.0, None, None, Copy { video: true, audio: true, hevc: false }).unwrap();
    let mut child = commonty_movies_convert::sandbox::command("ffmpeg", &a).expect("contained").stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
    pid.set(child.id()).unwrap();
    let mut seg = Segments::new(child.stdout.take().unwrap());
    let Some(Piece::Init(_)) = seg.next_piece().unwrap() else { panic!("init first") };
    let mut media = 0;
    while let Some(p) = seg.next_piece().unwrap() { assert!(matches!(p, Piece::Media(_))); media += 1; }
    assert!(child.wait().unwrap().success());
    // twelve seconds, two keyframes: a piece a second, not one a keyframe
    assert!(media >= 10, "{media} pieces");
}

// a big film's first picture reads little of it: ffmpeg's probe jumps from
// the header to the index at the end and back, and each jump was answered
// with four megabytes read from storage (from a box, seconds) before ffmpeg
// saw its first byte
#[test]
fn a_first_picture_reads_little_of_a_big_film() {
    use commonty_movies_convert::plan::{args_copying, Copy};
    use std::sync::atomic::{AtomicU64, Ordering};
    if !have_ffmpeg() { eprintln!("no ffmpeg here: skipped"); return; }
    let src = std::env::temp_dir().join(format!("movies-big-{}.mkv", std::process::id()));
    let made = std::process::Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=25:duration=40",
        "-f", "lavfi", "-i", "sine=frequency=440:duration=40", "-c:v", "libx264", "-preset", "ultrafast", "-b:v", "12M", "-g", "50", "-pix_fmt", "yuv420p", "-c:a", "ac3", "-shortest"]).arg(&src).status();
    if !made.is_ok_and(|s| s.success()) { eprintln!("no ffmpeg here: skipped"); return; }
    let bytes = std::fs::read(&src).unwrap();
    std::fs::remove_file(&src).ok();
    assert!(bytes.len() > 20 << 20, "a big film: {} bytes", bytes.len());
    let total = bytes.len() as u64;
    let bytes = Arc::new(bytes);
    for from in [30.0, 0.0] {
        let read = Arc::new(AtomicU64::new(0));
        let (r2, b2) = (read.clone(), bytes.clone());
        let pid = Arc::new(OnceLock::new());
        let s = start("127.0.0.1".parse().unwrap(), total, "application/octet-stream",
            Arc::new(move |at, len| { r2.fetch_add(len, Ordering::SeqCst); Ok(b2[at as usize..(at + len).min(total) as usize].to_vec()) }), Peer::Process(pid.clone())).unwrap();
        let a = args_copying(&s.url, "mkv", Encoder::Software, Target::COPY, from, None, None, Copy { video: true, audio: true, hevc: false }).unwrap();
        let mut child = commonty_movies_convert::sandbox::command("ffmpeg", &a).expect("contained").stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
        pid.set(child.id()).unwrap();
        let mut seg = Segments::new(child.stdout.take().unwrap());
        let Some(Piece::Init(_)) = seg.next_piece().unwrap() else { panic!("init first") };
        let Some(Piece::Media(_)) = seg.next_piece().unwrap() else { panic!("a picture next") };
        let got = read.load(Ordering::SeqCst);
        let _ = child.kill();
        let _ = child.wait();
        // a second of this 12 Mbit/s film is 1.5 MB, the whole of it 23 MB (all
        // of it was read before)
        assert!(got < 6 << 20, "from {from} s: {} kB read for the first picture", got >> 10);
    }
}

// the text tracks of a Matroska file ffmpeg wrote (SRT and ASS), read from
// its clusters as cues
#[test]
fn import_reads_a_matroska_files_text_tracks() {
    use commonty_movies_core::subtitles::{mkv_text, vtt};
    if !have_ffmpeg() { eprintln!("no ffmpeg here: skipped"); return; }
    let dir = std::env::temp_dir().join(format!("movies-subs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let srt = dir.join("a.srt");
    std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,500\nFirst line\n\n2\n00:00:04,000 --> 00:00:05,000\n<i>Second</i>\n").unwrap();
    let out = dir.join("a.mkv");
    let made = std::process::Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=160x120:rate=10:duration=6"])
        .arg("-i").arg(&srt).arg("-i").arg(&srt)
        .args(["-map", "0:v", "-map", "1:s", "-map", "2:s", "-c:v", "mpeg2video", "-c:s:0", "srt", "-c:s:1", "ass", "-metadata:s:s:0", "language=eng", "-metadata:s:s:1", "language=fre"])
        .arg(&out).status();
    if !made.is_ok_and(|s| s.success()) { eprintln!("no ffmpeg here: skipped"); return; }
    let bytes = std::fs::read(&out).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    let tracks = mkv_text(&bytes);
    assert_eq!(tracks.len(), 2, "{tracks:?}");
    for (t, lang) in tracks.iter().zip(["eng", "fre"]) {
        assert_eq!(t.language, lang);
        let texts: Vec<(u64, &str)> = t.cues.iter().map(|c| (c.start_ms, c.text.trim())).collect();
        assert_eq!(texts, [(1000, "First line"), (4000, "Second")], "{}", t.codec);
        assert_eq!(t.cues[0].end_ms, 2500);
        assert!(vtt(&t.cues).contains("00:00:01.000 --> 00:00:02.500\nFirst line"));
    }
}

// a real DVD picture subtitle (tests/fixtures/vobsub.sh: spumux, mencoder
// and mkvmerge made it, never ffmpeg): import names its track a picture
// one, and a conversion burning it in shows it while it is on, from the
// start and from a seek into it, and never when it is off
#[test]
fn a_picture_subtitle_is_burned_in() {
    use commonty_movies_convert::plan::{args_copying, Copy};
    use commonty_movies_core::probe::probe;
    use commonty_movies_core::subtitles::is_image;
    let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/vobsub.mkv")).unwrap();
    let p = probe("mkv", &bytes).expect("the fixture is read");
    let text: Vec<_> = p.tracks.iter().filter(|t| t.kind == "text").collect();
    assert_eq!(text.len(), 1, "{:?}", p.tracks);
    assert_eq!((text[0].codec.as_str(), text[0].language.as_str()), ("S_VOBSUB", "eng"));
    assert!(is_image(&text[0].codec));
    if !have_ffmpeg() { eprintln!("no ffmpeg here: skipped"); return; }
    let dir = std::env::temp_dir().join(format!("movies-burn-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // the converted film from `from`, and how bright the subtitle's place is
    // `at` seconds into what came out
    let bright = |from: f64, burn: Option<u32>, at: f64| -> usize {
        let total = bytes.len() as u64;
        let b2 = bytes.clone();
        let pid = Arc::new(OnceLock::new());
        let s = start("127.0.0.1".parse().unwrap(), total, "application/octet-stream",
            Arc::new(move |at, len| Ok(b2[at as usize..(at + len).min(total) as usize].to_vec())), Peer::Process(pid.clone())).unwrap();
        let a = args_copying(&s.url, "mkv", Encoder::Software, Target { height: 480, kbps: 1000 }, from, None, burn, Copy::default()).unwrap();
        let mut child = commonty_movies_convert::sandbox::command("ffmpeg", &a).expect("contained").stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
        pid.set(child.id()).unwrap();
        let mut out = Vec::new();
        child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
        assert!(child.wait().unwrap().success());
        let f = dir.join(format!("{from}-{burn:?}.mp4"));
        std::fs::write(&f, &out).unwrap();
        // the box's place, cut out, at 1/10 size, as grey
        let o = std::process::Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-i"]).arg(&f)
            .args(["-ss", &format!("{at:.2}"), "-frames:v", "1", "-vf", "scale=720:480,crop=240:60:240:360,scale=24:6", "-f", "rawvideo", "-pix_fmt", "gray", "-"]).output().unwrap();
        assert!(o.status.success() && o.stdout.len() == 24 * 6, "{}", String::from_utf8_lossy(&o.stderr));
        o.stdout.iter().filter(|v| **v > 128).count()
    };
    assert!(bright(0.0, Some(0), 1.0) > 100, "shown while it is on");
    assert_eq!(bright(0.0, Some(0), 1.9), 0, "gone once it is off");
    assert_eq!(bright(0.0, None, 1.0), 0, "never without burning");
    // a seek into it: the subtitle that began before is there at once
    assert!(bright(1.0, Some(0), 0.1) > 100, "shown after a seek into it");
    assert_eq!(bright(1.0, Some(0), 0.9), 0);
    std::fs::remove_dir_all(&dir).ok();
}

// A box's children (or a file's top boxes): type and body.
fn boxes(b: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 8 <= b.len() {
        let size = u32::from_be_bytes(b[at..at + 4].try_into().unwrap()) as usize;
        if size < 8 || at + size > b.len() { break; }
        out.push((b[at + 4..at + 8].try_into().unwrap(), &b[at + 8..at + size]));
        at += size;
    }
    out
}
fn find<'a>(b: &'a [u8], path: &[&[u8; 4]]) -> Vec<&'a [u8]> {
    let Some((first, rest)) = path.split_first() else { return vec![b] };
    boxes(b).into_iter().filter(|(k, _)| k == *first).flat_map(|(_, body)| find(body, rest)).collect()
}

// a rewrap from a seek labels each picture with its own time, as a
// MediaSource reads it (the fragment's decode time plus the sample's
// composition offset, no edit list): the first, the keyframe before the
// seek, at its time in the film. ffmpeg's frag_discont labelled them one
// or two frames late; Segments::retimed moves them back
#[test]
fn a_rewrap_from_a_seek_labels_each_picture_with_its_own_time() {
    use commonty_movies_convert::plan::{args_copying, retimes, Copy};
    if !have_ffmpeg() { eprintln!("no ffmpeg here: skipped"); return; }
    let src = std::env::temp_dir().join(format!("movies-labels-{}.mkv", std::process::id()));
    let made = std::process::Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x240:rate=24:duration=8",
        "-f", "lavfi", "-i", "sine=frequency=440:duration=8", "-c:v", "libx264", "-bf", "2", "-g", "48", "-pix_fmt", "yuv420p", "-c:a", "ac3", "-shortest"]).arg(&src).status();
    if !made.is_ok_and(|s| s.success()) { eprintln!("no ffmpeg here: skipped"); return; }
    let bytes = std::fs::read(&src).unwrap();
    std::fs::remove_file(&src).ok();
    let copy = Copy { video: true, audio: true, hevc: false };
    assert!(retimes(5.0, None, copy) && !retimes(0.0, None, copy) && !retimes(5.0, Some(0), copy) && !retimes(5.0, None, Copy::default()));
    let total = bytes.len() as u64;
    let pid = Arc::new(OnceLock::new());
    let s = start("127.0.0.1".parse().unwrap(), total, "application/octet-stream",
        Arc::new(move |at, len| Ok(bytes[at as usize..(at + len).min(total) as usize].to_vec())), Peer::Process(pid.clone())).unwrap();
    let a = args_copying(&s.url, "mkv", Encoder::Software, Target::COPY, 5.0, None, None, copy).unwrap();
    let mut child = commonty_movies_convert::sandbox::command("ffmpeg", &a).expect("contained").stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
    pid.set(child.id()).unwrap();
    let mut seg = Segments::retimed(child.stdout.take().unwrap());
    let Some(Piece::Init(init)) = seg.next_piece().unwrap() else { panic!("init first") };
    let trak = find(&init, &[b"moov", b"trak"])[0];
    let mdhd = find(trak, &[b"mdia", b"mdhd"])[0];
    let scale = f64::from(u32::from_be_bytes(if mdhd[0] == 1 { mdhd[20..24].try_into().unwrap() } else { mdhd[12..16].try_into().unwrap() }));
    // the first fragment's first sample, the keyframe: its decode time plus its composition offset
    let Some(Piece::Media(m)) = seg.next_piece().unwrap() else { panic!("media next") };
    let traf = find(&m, &[b"moof", b"traf"])[0];
    let tfdt = find(traf, &[b"tfdt"])[0];
    let base = if tfdt[0] == 1 { u64::from_be_bytes(tfdt[4..12].try_into().unwrap()) } else { u64::from(u32::from_be_bytes(tfdt[4..8].try_into().unwrap())) } as f64;
    let trun = find(traf, &[b"trun"])[0];
    let flags = u32::from_be_bytes([0, trun[1], trun[2], trun[3]]);
    let at = 8 + [0x1, 0x4, 0x100, 0x200, 0x400].iter().filter(|&&bit| flags & bit != 0).count() * 4;
    let cts = if flags & 0x800 != 0 { let v = u32::from_be_bytes(trun[at..at + 4].try_into().unwrap()); if trun[0] == 1 { f64::from(v as i32) } else { f64::from(v) } } else { 0.0 };
    let first = (base + cts) / scale;
    while seg.next_piece().unwrap().is_some() {}
    assert!(child.wait().unwrap().success());
    // the keyframe before five seconds is at four
    assert!((first - 4.0).abs() < 0.002, "the first picture labelled {first}, the film has it at 4");
}

// A film as films come (H.264 with B-frames, AC-3, chapters, subtitles)
// rewrapped for the window: only its picture and sound, each fragment at
// the film's own time and the picture not shifted by an edit list (a
// MediaSource ignores them: from a seek the film played from its start,
// and the picture ran two frames behind the sound), from the start and
// from a seek
#[test]
fn a_rewrapped_film_keeps_its_own_times_and_no_chapter_track() {
    use commonty_movies_convert::plan::{args_copying, Copy};
    if !have_ffmpeg() { eprintln!("no ffmpeg here: skipped"); return; }
    let dir = std::env::temp_dir().join(format!("movies-sync-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ch.txt"), ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=4000\ntitle=One\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=4000\nEND=8000\ntitle=Two\n").unwrap();
    std::fs::write(dir.join("a.srt"), "1\n00:00:01,000 --> 00:00:02,000\nHello\n").unwrap();
    let src = dir.join("film.mkv");
    let made = std::process::Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x240:rate=24:duration=8",
        "-f", "lavfi", "-i", "anullsrc=r=48000:cl=5.1"]).arg("-i").arg(dir.join("ch.txt")).arg("-i").arg(dir.join("a.srt"))
        .args(["-map", "0:v", "-map", "1:a", "-map", "3:s", "-map_chapters", "2", "-t", "8", "-c:v", "libx264", "-bf", "2", "-g", "48", "-pix_fmt", "yuv420p", "-c:a", "ac3", "-c:s", "srt"])
        .arg(&src).status();
    if !made.is_ok_and(|s| s.success()) { eprintln!("no ffmpeg here: skipped"); return; }
    let bytes = std::fs::read(&src).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    for from in [0.0, 3.0] {
        let total = bytes.len() as u64;
        let b2 = bytes.clone();
        let pid = Arc::new(OnceLock::new());
        let s = start("127.0.0.1".parse().unwrap(), total, "application/octet-stream",
            Arc::new(move |at, len| Ok(b2[at as usize..(at + len).min(total) as usize].to_vec())), Peer::Process(pid.clone())).unwrap();
        let a = args_copying(&s.url, "mkv", Encoder::Software, Target::COPY, from, None, None, Copy { video: true, audio: true, hevc: false }).unwrap();
        let mut child = commonty_movies_convert::sandbox::command("ffmpeg", &a).expect("contained").stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
        pid.set(child.id()).unwrap();
        let mut seg = Segments::new(child.stdout.take().unwrap());
        let Some(Piece::Init(init)) = seg.next_piece().unwrap() else { panic!("init first") };
        let handlers: Vec<&[u8]> = find(&init, &[b"moov", b"trak", b"mdia", b"hdlr"]).into_iter().map(|h| &h[8..12]).collect();
        assert_eq!(handlers, [&b"vide"[..], b"soun"], "picture and sound only, from {from}");
        // an edit list, where there is one, shifts no track by more than a
        // sound encoder's priming (the B-frames' two frames are 83 ms)
        for trak in find(&init, &[b"moov", b"trak"]) {
            let mdhd = find(trak, &[b"mdia", b"mdhd"])[0];
            let scale = i64::from(u32::from_be_bytes(if mdhd[0] == 1 { mdhd[20..24].try_into().unwrap() } else { mdhd[12..16].try_into().unwrap() }));
            for elst in find(trak, &[b"edts", b"elst"]) {
                let media_time = if elst[0] == 1 { i64::from_be_bytes(elst[16..24].try_into().unwrap()) } else { i64::from(i32::from_be_bytes(elst[12..16].try_into().unwrap())) };
                assert!(media_time * 50 <= scale, "a track shifted by {media_time}/{scale} s from {from}");
            }
        }
        let Some(Piece::Media(first)) = seg.next_piece().unwrap() else { panic!("media next") };
        // the picture's first fragment at the film's own time: the keyframe
        // at or before `from` (one every two seconds), never moved to 0
        let video_scale = {
            let trak = find(&init, &[b"moov", b"trak"])[0];
            let mdhd = find(trak, &[b"mdia", b"mdhd"])[0];
            f64::from(u32::from_be_bytes(if mdhd[0] == 1 { mdhd[20..24].try_into().unwrap() } else { mdhd[12..16].try_into().unwrap() }))
        };
        let tfdt = find(&first, &[b"moof", b"traf", b"tfdt"])[0];
        let at = if tfdt[0] == 1 { u64::from_be_bytes(tfdt[4..12].try_into().unwrap()) } else { u64::from(u32::from_be_bytes(tfdt[4..8].try_into().unwrap())) } as f64 / video_scale;
        assert!(at <= from + 0.01 && at > from - 2.1, "the first fragment at {at} s from {from}");
        // and the sound's beside it, never before 0 (a time near 2^64)
        for t in find(&first, &[b"moof", b"traf", b"tfdt"]) {
            let x = if t[0] == 1 { u64::from_be_bytes(t[4..12].try_into().unwrap()) } else { u64::from(u32::from_be_bytes(t[4..8].try_into().unwrap())) };
            assert!(x < 1 << 40, "a fragment at {x} from {from}");
        }
        // the picture's runs may say a frame shows before it decodes
        let runs = find(&first, &[b"moof", b"traf", b"trun"]);
        assert!(!runs.is_empty() && runs.iter().all(|t| t[0] == 1), "runs of version 1 from {from}");
        while seg.next_piece().unwrap().is_some() {}
        assert!(child.wait().unwrap().success());
    }
}

// ffmpeg never reads a film bare: with nothing to contain it, no command;
// where bubblewrap cannot make its namespaces (stock Ubuntu 24.04), Landlock
// and seccomp hold it: nothing written, nothing read outside the system's
// folders, nothing else executed, and every connect, to any port or host,
// reaches its session on 127.0.0.1 and nothing else
#[cfg(target_os = "linux")]
#[test]
fn without_namespaces_ffmpeg_is_held_by_landlock_or_refused() {
    use commonty_movies_convert::sandbox::{command_with, Containment, UNSAFE};
    use std::io::{Read, Write};
    assert_eq!(command_with("/bin/sh", &[], None).err().as_deref(), Some(UNSAFE), "never bare");
    let Ok(_) = command_with("/bin/bash", &[], Some(Containment::Landlock)) else {
        eprintln!("no Landlock with ports here: refused, which is the other right answer");
        return;
    };
    let dir = std::env::temp_dir().join(format!("movies-landlock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("secret"), "x").unwrap();
    let session = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let (sp, op) = (session.local_addr().unwrap().port(), other.local_addr().unwrap().port());
    std::thread::spawn(move || { for s in session.incoming().flatten() { let _ = (&s).write_all(b"session\n"); } });
    std::thread::spawn(move || { for s in other.incoming().flatten() { let _ = (&s).write_all(b"other\n"); } });
    // the socket it gets does not block, as ffmpeg wants it: a plain `read`
    // gives up when nothing is there yet, one with `-t` waits until the line
    // comes or the other side closes
    let script = format!(r#"r() {{ if ( eval "$1" ) 2>/dev/null; then echo "$2 yes"; else echo "$2 no"; fi; }}
r 'echo x > {d}/written' write
r 'read l < {d}/secret' read
r '/usr/bin/true' exec
reach() {{ ( exec 3<>"/dev/tcp/$2/$3" && read -t 60 -r l <&3 && echo "$1 $l" ) 2>/dev/null || echo "$1 none"; }}
reach other 127.0.0.1 {op}
reach session 127.0.0.1 {sp}
reach far 192.0.2.1 {sp}
reach v6 ::1 {op}
"#, d = dir.display());
    let args = vec!["-c".to_string(), script, "_".into(), format!("http://127.0.0.1:{sp}/token/v")];
    let mut child = command_with("/bin/bash", &args, Some(Containment::Landlock)).unwrap()
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
    child.wait().unwrap();
    assert!(!dir.join("written").exists(), "{out}");
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(out, "write no\nread no\nexec no\nother session\nsession session\nfar session\nv6 session\n");
}

// and real ffmpeg works so: a film rewrapped under Landlock alone
#[cfg(target_os = "linux")]
#[test]
fn ffmpeg_converts_under_landlock() {
    use commonty_movies_convert::sandbox::{command_with, Containment};
    if !have_ffmpeg() { eprintln!("no ffmpeg here: skipped"); return; }
    let src = std::env::temp_dir().join(format!("movies-ll-{}.mkv", std::process::id()));
    let made = std::process::Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x240:rate=25:duration=4",
        "-c:v", "libx264", "-g", "25", "-pix_fmt", "yuv420p"]).arg(&src).status();
    if !made.is_ok_and(|s| s.success()) { eprintln!("no ffmpeg here: skipped"); return; }
    let bytes = std::fs::read(&src).unwrap();
    std::fs::remove_file(&src).ok();
    let total = bytes.len() as u64;
    let pid = Arc::new(OnceLock::new());
    let s = start("127.0.0.1".parse().unwrap(), total, "application/octet-stream",
        Arc::new(move |at, len| Ok(bytes[at as usize..(at + len).min(total) as usize].to_vec())), Peer::Process(pid.clone())).unwrap();
    let a = commonty_movies_convert::plan::args_copying(&s.url, "mkv", Encoder::Software, Target::COPY, 0.0, None, None,
        commonty_movies_convert::plan::Copy { video: true, audio: false, hevc: false }).unwrap();
    let Ok(mut c) = command_with("ffmpeg", &a, Some(Containment::Landlock)) else { eprintln!("no Landlock with ports here: skipped"); return };
    let mut child = c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
    pid.set(child.id()).unwrap();
    let mut seg = Segments::new(child.stdout.take().unwrap());
    assert!(matches!(seg.next_piece().unwrap(), Some(Piece::Init(_))));
    let mut media = 0;
    while seg.next_piece().unwrap().is_some() { media += 1; }
    assert!(child.wait().unwrap().success() && media > 0);
}

// ffmpeg reads the session over one kept-open connection, converting and
// remuxing alike: a new one for each seek lost a film's last frames (what
// that did is `a_picture_subtitle_is_burned_in`'s to catch)
#[test]
fn ffmpeg_keeps_its_connection_open() {
    use commonty_movies_convert::plan::{args_copying, Copy};
    for copy in [Copy::default(), Copy { video: true, ..Copy::default() }] {
        let a = args_copying("http://127.0.0.1:1/t/v", "mkv", Encoder::Software, Target { height: 480, kbps: 1000 }, 0.0, None, None, copy).unwrap();
        let at = |s: &str| a.iter().position(|x| x == s).unwrap_or_else(|| panic!("{s}: {a:?}"));
        assert_eq!(a[at("-multiple_requests") + 1], "1");
        assert!(at("-multiple_requests") < at("-i"), "an option of the input's");
    }
}
