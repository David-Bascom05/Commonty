use super::*;
use crate::movies_convert::{convert_here, Pieces};
use commonty_movies_convert::plan::Target;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const HERE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

fn ffmpeg(args: &[&str]) -> Vec<u8> {
    let out = Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]).args(args).output().expect("ffmpeg, for the test's film");
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

// a film of 24 s: keyframes far apart and uneven, pictures shown in another
// order than they are decoded, a sound no TV takes, and its bytes
fn film(name: &str, more: &[&str]) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    let args = [&["-f", "lavfi", "-i", "testsrc2=size=320x180:rate=24000/1001:duration=24", "-f", "lavfi", "-i", "sine=frequency=440:duration=24", "-shortest"][..], more, &[path.to_str().unwrap()]].concat();
    ffmpeg(&args);
    (dir, path)
}
const H264: &[&str] = &["-c:v", "libx264", "-preset", "ultrafast", "-bf", "3", "-g", "250", "-force_key_frames", "0,5.1,9.7,16.4", "-pix_fmt", "yuv420p", "-c:a", "ac3"];

// as the library knows it, converted here; how often a conversion began is counted
fn of(path: &std::path::Path, subs: &[&str], begun: Arc<AtomicUsize>) -> Film {
    let bytes = Arc::new(std::fs::read(path).unwrap());
    let container = path.extension().unwrap().to_str().unwrap().to_string();
    let p = commonty_movies_core::probe::probe(&container, &*bytes).unwrap();
    let track = |kind: &str| p.tracks.iter().find(|t| t.kind == kind).map(|t| t.codec.clone());
    let b = bytes.clone();
    let read: Ranges = Arc::new(move |at, len| Ok(b[at as usize..((at + len) as usize).min(b.len())].to_vec()));
    let (size, r2, c2) = (bytes.len() as u64, read.clone(), container.clone());
    Film {
        size, container, mime: None, picture: track("video").unwrap(), sound: track("audio"), ms: p.duration_ms,
        subs: subs.iter().map(|s| s.to_string()).collect(), read,
        subtitle: Arc::new(|n| Ok(format!("WEBVTT\n\n00:00:01.000 --> 00:00:04.000\nline {n}\n\n"))),
        convert: Arc::new(move |from, copy, burn| { begun.fetch_add(1, Ordering::SeqCst); convert_here(size, &c2, r2.clone(), Target::for_link(12_000), from, copy, burn) }),
    }
}

// the picture a file shows at `at`: a grey 64 by 36
fn seen(input: &str, at: f64) -> Vec<u8> {
    let b = ffmpeg(&["-copyts", "-i", input, "-map", "0:v:0", "-vf", &format!("select=gte(t\\,{at:.4}),scale=64:36:flags=area,format=gray"), "-frames:v", "1", "-f", "rawvideo", "-"]);
    assert_eq!(b.len(), 64 * 36, "no picture at {at}");
    b
}
// the picture a TV shows after a jump to `at`: the list read, the piece that
// holds it found and fetched with the init, and decoded with nothing before.
// (ffmpeg itself jumps in no HLS of fragments, its own included, and reads
// one whose pictures are not decoded in order `late`, its own too)
fn tv_shows(url: &str, at: f64, late: f64) -> Vec<u8> {
    let of = |name: &str| { let (head, b) = get(&url.replace("m.m3u8", name), ""); assert!(head.starts_with("HTTP/1.1 200"), "{name}: {head}"); b };
    let list = String::from_utf8(of("v.m3u8")).unwrap();
    let mut end = 0.0;
    let n = list.lines().filter_map(|l| l.strip_prefix("#EXTINF:")).position(|l| { end += l.trim_end_matches(',').parse::<f64>().unwrap(); at < end }).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("p.mp4");
    // the piece first: a TV after a jump may ask in either order
    let piece = of(&format!("{n}.m4s"));
    std::fs::write(&file, [of("i.mp4"), piece].concat()).unwrap();
    seen(file.to_str().unwrap(), at + late)
}
fn apart(a: &[u8], b: &[u8]) -> f64 { a.iter().zip(b).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / a.len() as f64 }

// every picture's or sound's time, in the order it is shown
fn times(input: &str, stream: &str) -> Vec<f64> {
    let out = String::from_utf8(ffmpeg(&["-copyts", "-i", input, "-map", stream, "-c", "copy", "-f", "framecrc", "-"])).unwrap();
    let tb = out.lines().find_map(|l| l.strip_prefix("#tb 0: ")).unwrap().split_once('/').map(|(a, b)| a.parse::<f64>().unwrap() / b.parse::<f64>().unwrap()).unwrap();
    let mut t: Vec<f64> = out.lines().filter(|l| !l.starts_with('#')).map(|l| l.split(',').nth(2).unwrap().trim().parse::<f64>().unwrap() * tb).collect();
    t.sort_by(f64::total_cmp);
    t
}

fn get(url: &str, more: &str) -> (String, Vec<u8>) {
    use std::io::{Read, Write};
    let (host, path) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
    let mut s = std::net::TcpStream::connect(host).unwrap();
    write!(s, "GET /{path} HTTP/1.1\r\nHost: x\r\n{more}Connection: close\r\n\r\n").unwrap();
    let mut b = Vec::new();
    s.read_to_end(&mut b).unwrap();
    let at = b.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    (String::from_utf8_lossy(&b[..at]).into_owned(), b[at..].to_vec())
}

// H.264 with AC-3 in Matroska, what most refused films are: its own picture
// reaches the TV whole, each at its time, wherever the TV jumps
#[cfg(target_os = "linux")]
#[test]
fn a_matroska_films_own_picture_plays_on_a_tv_wherever_it_jumps() {
    let (_dir, path) = film("f.mkv", H264);
    let source = path.to_str().unwrap();
    let begun = Arc::new(AtomicUsize::new(0));
    let s = Showing::new(of(&path, &[], begun.clone()), false, HERE, true, Subs::default(), 0.0).unwrap();
    assert_eq!(s.how(), How::Copied);
    let m = s.serve().unwrap();
    assert!(m.pieces && m.url.ends_with("/m.m3u8") && m.mime == "application/vnd.apple.mpegurl", "{m:?}");
    let list = String::from_utf8(get(&m.url.replace("m.m3u8", "v.m3u8"), "").1).unwrap();
    assert!(list.contains("#EXTINF:5.1") && list.ends_with("#EXT-X-ENDLIST\n"), "{list}");

    // from the start to the end, one conversion, no picture lost or moved
    let (whole, there) = (times(source, "0:v:0"), times(&m.url, "0:v:0"));
    assert_eq!(begun.load(Ordering::SeqCst), 1);
    assert_eq!(whole.len(), there.len());
    let late = there[0];
    assert!(late < 0.09 && whole.iter().zip(&there).all(|(a, b)| (a + late - b).abs() < 0.005), "{late} {:?}", whole.iter().zip(&there).find(|(a, b)| (*a + late - *b).abs() >= 0.005));

    // on, back, to the last piece: the very picture the film has there
    for at in [17.51, 3.01, 10.21, 21.01] {
        assert!(apart(&seen(source, at), &tv_shows(&m.url, at, late)) < 0.5, "another picture at {at}");
    }
    s.end();
}

// an old picture codec: all of it converted, and the times still the film's
#[cfg(target_os = "linux")]
#[test]
fn a_film_no_tv_plays_is_converted_and_keeps_its_time() {
    let (_dir, path) = film("f.mkv", &["-c:v", "mpeg4", "-qscale:v", "2", "-c:a", "ac3"]);
    let source = path.to_str().unwrap();
    // cast from the middle: it begins there, not at the start
    let begun = Arc::new(AtomicUsize::new(0));
    let s = Showing::new(of(&path, &[], begun.clone()), false, HERE, true, Subs::default(), 13.0).unwrap();
    assert_eq!((s.how(), begun.load(Ordering::SeqCst)), (How::Converted, 1));
    let m = s.serve().unwrap();
    for at in [13.51, 21.01, 5.51] {
        let (tv, right) = (tv_shows(&m.url, at, 0.083), seen(source, at));
        let later = seen(source, at + 0.5);
        assert!(apart(&tv, &right) < 6.0 && apart(&tv, &right) < apart(&tv, &later), "at {at}: {} from its own, {} from half a second later", apart(&tv, &right), apart(&tv, &later));
    }
    let (picture, sound) = (times(&m.url, "0:v:0"), times(&m.url, "0:a:0"));
    let gap = |t: &[f64]| t.windows(2).map(|w| w[1] - w[0]).fold(0.0, f64::max);
    assert!(gap(&picture) < 0.09 && gap(&sound) < 0.05, "a gap: {} {}", gap(&picture), gap(&sound));
    assert!((picture.last().unwrap() - 24.0).abs() < 0.2 && (sound.last().unwrap() - 24.0).abs() < 0.2);
}

// a TV that refuses the picture as it is gets it converted, at a new address;
// the old one is dead. After that there is nothing more to give
#[cfg(target_os = "linux")]
#[test]
fn a_refused_picture_is_converted_and_the_old_address_ends() {
    let (_dir, path) = film("f.mkv", H264);
    let s = Showing::new(of(&path, &[], Default::default()), false, HERE, true, Subs::default(), 0.0).unwrap();
    let first = s.serve().unwrap();
    assert_eq!(s.stale(), (false, false));
    let second = s.again(Why::Refused).unwrap().unwrap();
    assert_eq!(s.how(), How::Converted);
    assert_ne!(first.url, second.url);
    let host = |u: &str| u.strip_prefix("http://").unwrap().split_once('/').unwrap().0.to_string();
    let until = Instant::now() + Duration::from_secs(5);
    while std::net::TcpStream::connect(host(&first.url)).is_ok() { assert!(Instant::now() < until, "still served"); std::thread::sleep(Duration::from_millis(20)); }
    assert!(get(&second.url.replace("m.m3u8", "2.m4s"), "").0.starts_with("HTTP/1.1 200"));
    assert_eq!(s.again(Why::Refused).unwrap(), None);
}

// Cast is given the subtitles beside the film, whether it goes as it is or in
// pieces; AirPlay finds them in the film's list, so the film goes in pieces
#[cfg(target_os = "linux")]
#[test]
fn subtitles_reach_both_kinds_of_tv() {
    let (_dir, path) = film("f.mp4", &["-c:v", "libx264", "-preset", "ultrafast", "-g", "120", "-c:a", "aac"]);
    let begun = Arc::new(AtomicUsize::new(0));
    let chosen = |n| Subs { text: Some(n), burn: None };
    let cast = Showing::new(of(&path, &["eng", "deu"], begun.clone()), true, HERE, true, chosen(1), 0.0).unwrap();
    let m = cast.serve().unwrap();
    assert_eq!((m.pieces, m.shown, m.subs.len(), m.subs[1].1.as_str()), (false, Some(1), 2, "deu"));
    let (head, text) = get(&m.subs[1].0, "");
    assert!(head.contains("Content-Type: text/vtt") && head.contains("Access-Control-Allow-Origin: *") && text.starts_with(b"WEBVTT") && String::from_utf8(text).unwrap().contains("line 1"), "{head}");
    assert!(get(&m.url, "Range: bytes=0-9\r\n").0.contains("Content-Range: bytes 0-9/"));
    // others chosen: the TV has them already
    assert_eq!(cast.subtitles(chosen(0)).unwrap(), None);
    assert_eq!(begun.load(Ordering::SeqCst), 0, "nothing converted");

    let play = Showing::new(of(&path, &["eng", "deu"], begun.clone()), true, HERE, false, Subs::default(), 0.0).unwrap();
    assert!(!play.serve().unwrap().pieces);
    let m = play.subtitles(chosen(1)).unwrap().expect("loaded anew");
    assert_eq!((m.pieces, m.subs.len(), play.how()), (true, 0, How::Copied));
    let list = String::from_utf8(get(&m.url, "").1).unwrap();
    assert!(list.contains("LANGUAGE=\"deu\",DEFAULT=YES") && list.contains("LANGUAGE=\"eng\",DEFAULT=NO"), "{list}");
    let of = |name: &str| String::from_utf8(get(&m.url.replace("m.m3u8", name), "").1).unwrap();
    assert!(of("t1.m3u8").contains("\nt1.vtt\n") && of("t1.vtt").contains("line 1"));
    assert!(get(&m.url.replace("m.m3u8", "t2.vtt"), "").0.starts_with("HTTP/1.1 404"));
}

// ---- the relay alone, over conversions made up here

const LONG_MS: u64 = 400_000;

// a conversion that goes on giving a fragment every two seconds, up to `most`
// of them, then ends as `end` says; told once it is stopped
fn made_up(most: usize, end: Result<(), &'static str>) -> (Shared, Stop) {
    let pieces: Shared = Arc::new((Mutex::new(Pieces::default()), Condvar::new()));
    let p = pieces.clone();
    std::thread::spawn(move || {
        if !crate::movies_convert::tests::push_for_test(&p, Ok(Some(boxes::init()))) { return; }
        for n in 0..most as u64 { if !crate::movies_convert::tests::push_for_test(&p, Ok(Some(boxes::fragment(n * 2000)))) { return; } }
        crate::movies_convert::tests::push_for_test(&p, end.map(|()| None).map_err(std::io::Error::other));
    });
    let read: Ranges = Arc::new(|_, _| Ok(Vec::new()));
    let serve = serve::start(HERE, 1, "application/octet-stream", read, serve::Peer::FirstAddress).unwrap();
    (pieces, Stop::Here { child: Arc::default(), _serve: serve })
}

mod boxes {
    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> { [&(8 + body.len() as u32).to_be_bytes()[..], kind, body].concat() }
    fn ints(n: &[u32]) -> Vec<u8> { n.iter().flat_map(|x| x.to_be_bytes()).collect() }
    pub fn init() -> Vec<u8> {
        let mdia = bx(b"mdia", &[bx(b"mdhd", &ints(&[0, 0, 0, 1000])), bx(b"hdlr", &[&[0; 8][..], b"vide"].concat())].concat());
        bx(b"moov", &bx(b"trak", &[bx(b"tkhd", &ints(&[0, 0, 0, 1])), mdia].concat()))
    }
    pub fn fragment(at: u64) -> Vec<u8> {
        let traf = [bx(b"tfhd", &ints(&[0x2_0000, 1])), bx(b"tfdt", &[&ints(&[0x100_0000])[..], &at.to_be_bytes()].concat()), bx(b"trun", &ints(&[0x4, 1, 0x200_0000]))].concat();
        [bx(b"moof", &bx(b"traf", &traf)), bx(b"mdat", &[7; 9])].concat()
    }
}

type Seen<T> = Arc<Mutex<Vec<T>>>;

fn relay(make: impl Fn(usize) -> (Shared, Stop) + Send + Sync + 'static) -> (Arc<Relay>, Seen<f64>, Seen<Shared>) {
    let (asked, runs) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
    let (a, r) = (asked.clone(), runs.clone());
    let begin: Begin = Arc::new(move |from| {
        let n = { let mut a = a.lock().unwrap(); a.push(from); a.len() };
        let (p, s) = make(n);
        r.lock().unwrap().push(p.clone());
        Ok((p, s))
    });
    (Arc::new(Relay::new(Cuts::even(LONG_MS), begin)), asked, runs)
}
fn stopped(p: &Shared) -> bool { crate::movies_convert::tests::stopped(p) }

#[test]
fn a_jump_begins_another_conversion_and_ends_the_one_before() {
    let (r, asked, runs) = relay(|_| made_up(1000, Ok(())));
    for n in 0..6 { r.piece(n).unwrap(); }
    assert_eq!(*asked.lock().unwrap(), [0.0]);
    // a little on is waited for, a little back is still here
    r.piece(8).unwrap();
    r.piece(6).unwrap();
    assert_eq!(*asked.lock().unwrap(), [0.0]);
    r.piece(60).unwrap();
    assert_eq!(*asked.lock().unwrap(), [0.0, 240.0]);
    assert!(stopped(&runs.lock().unwrap()[0]) && !stopped(&runs.lock().unwrap()[1]));
    r.piece(1).unwrap();
    assert_eq!(*asked.lock().unwrap(), [0.0, 240.0, 4.0]);
    r.stop();
    assert!(runs.lock().unwrap().iter().all(stopped));
    assert_eq!(r.piece(2).unwrap_err(), "the cast ended");
    assert!(r.piece(1000).is_err());
}

// the TV jumps while an earlier piece is still being made: that one is given
// up, and never takes the conversion back
#[test]
fn a_piece_waited_for_gives_way_to_a_jump() {
    // the first conversion makes nothing
    let (r, asked, _) = relay(|n| if n == 1 { (Arc::default(), made_up(0, Ok(())).1) } else { made_up(1000, Ok(())) });
    let r2 = r.clone();
    let waiting = std::thread::spawn(move || r2.piece(0).map(|_| ()));
    while asked.lock().unwrap().is_empty() { std::thread::sleep(Duration::from_millis(5)); }
    let t = Instant::now();
    r.piece(50).unwrap();
    assert_eq!(waiting.join().unwrap().unwrap_err(), "the TV asked elsewhere");
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    assert_eq!(*asked.lock().unwrap(), [0.0, 200.0]);
}

// a conversion that breaks off (a box gone, the network) goes on in another,
// from the piece it broke off in; one that never begins is said
#[test]
fn a_conversion_that_breaks_off_goes_on_in_another() {
    let (r, asked, _) = relay(|n| made_up(if n == 1 { 7 } else { 1000 }, Err("the box went away")));
    for n in 0..8 { r.piece(n).unwrap_or_else(|e| panic!("{n}: {e}")); }
    assert_eq!(*asked.lock().unwrap(), [0.0, 12.0]);
    let (r, _, _) = relay(|_| made_up(0, Err("no picture")));
    assert_eq!(r.ready(0.0).unwrap_err(), "no picture");
}

// a film a little shorter than its length says: its last pieces are empty,
// and the TV comes to its end
#[test]
fn a_film_shorter_than_it_says_still_ends() {
    let (r, asked, _) = relay(|_| made_up(10, Ok(())));
    for n in 90..100 { r.piece(n).unwrap_or_else(|e| panic!("{n}: {e}")); }
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert_eq!(&r.piece(99).unwrap()[4..12], b"stypmsdh");
}

// several of a TV's requests at once are answered by one conversion
#[test]
fn requests_at_once_share_one_conversion() {
    let (r, asked, _) = relay(|_| made_up(1000, Ok(())));
    let all: Vec<_> = (0..3).map(|n| { let r = r.clone(); std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(20 * n)); r.piece(n as usize).map(|_| ()) }) }).collect();
    for t in all { t.join().unwrap().unwrap(); }
    assert_eq!(asked.lock().unwrap().len(), 1);
}
