use super::*;
use crate::movies_convert::Pieces;

const HERE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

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
