//! The model behind photos-select's `Finder`, on a made-up picture.
use commonty_photos_core::recipe::{Point, Rect};
use commonty_photos_look::{words::{self, Words}, Model, SIZES};
use commonty_photos_select::{Ask, Finder, How, Mask, Picture, Reading, Ready, Selecting, Why};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::PathBuf;

const P: fn(f32, f32) -> Point = |x, y| Point { x, y };

// a pinned file: handed in by the Nix check, else fetched once; any other is refused
fn pinned(given: &str, name: &str, url: &str, sha: &str) -> PathBuf {
    let hex = |b: &[u8]| Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect::<String>();
    if let Ok(p) = std::env::var(given) { return p.into(); }
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    if std::fs::read(&path).is_ok_and(|b| hex(&b) == sha) { return path; }
    let mut body = Vec::new();
    ureq::get(url).call().expect("model download").into_body().into_reader().read_to_end(&mut body).unwrap();
    assert_eq!(hex(&body), sha);
    let part = path.with_extension("part");
    std::fs::write(&part, &body).unwrap();
    std::fs::rename(&part, &path).unwrap();
    path
}
fn file() -> PathBuf { pinned("COMMONTY_TEST_SAM_MODEL", "sam2.1_hiera_tiny.pt", SIZES[0].url, SIZES[0].sha256) }
fn with_words() -> Model {
    let owl = pinned("COMMONTY_TEST_OWL_MODEL", "owlv2-base-patch16-ensemble.safetensors", words::URL, words::SHA256);
    let pieces = pinned("COMMONTY_TEST_OWL_PIECES", "owlv2-merges.txt", words::PIECES_URL, words::PIECES_SHA256);
    Model::open(&SIZES[0], &file(), 4, Box::new(move || Words::open(&owl, &pieces, 4).ok())).unwrap()
}

const W: u32 = 1200;
const H: u32 = 800;
fn ball(x: f32, y: f32, r: f32) -> bool { ((x - 0.3) * 1.5).hypot(y - 0.5) <= r }
fn boxes(x: f32, y: f32) -> bool { (y - 0.25).abs() <= 0.08 && [0.62, 0.75, 0.88].iter().any(|c| (x - c).abs() <= 0.045) }

// a ball with a spot on it and three small boxes, on a pale wall
fn picture() -> Picture {
    Picture::new(W, H, (0..W * H).map(|i| {
        let (x, y) = (((i % W) as f32 + 0.5) / W as f32, ((i / W) as f32 + 0.5) / H as f32);
        if ball(x, y, 0.08) { [0.9, 0.7, 0.05] } else if ball(x, y, 0.28) { [0.6, 0.03, 0.02] } else if boxes(x, y) { [0.02, 0.05, 0.45] } else { [0.3 + 0.1 * y, 0.35 + 0.1 * y, 0.4] }
    }).collect()).unwrap()
}
fn mask(on: impl Fn(f32, f32) -> bool) -> Mask {
    Mask::new(W, H, (0..W * H).map(|i| if on(((i % W) as f32 + 0.5) / W as f32, ((i / W) as f32 + 0.5) / H as f32) { 255 } else { 0 }).collect()).unwrap()
}

#[test]
fn it_finds_what_is_pointed_at_gone_round_and_in_a_box() {
    let model = Model::open(&SIZES[0], &file(), 4, Box::new(|| None)).unwrap();
    let p = picture();
    let read: Box<dyn Reading> = model.read(&p).unwrap();
    let mut s = Selecting::new("one", p).unwrap();
    let t = std::time::Instant::now();
    s.ask(&*read, Ask::Point(P(0.3, 0.7)), How::New).unwrap();
    println!("a tap at {W} by {H}: {:?}", t.elapsed());
    let good = |s: &Selecting, want: &Mask| { let o = s.mask().overlap(want).unwrap(); assert!(o > 0.95, "{o}"); };
    good(&s, &mask(|x, y| ball(x, y, 0.28)));
    let round = (0..30).map(|i| { let a = i as f32 / 30.0 * std::f32::consts::TAU; P(0.3 + 0.24 * a.cos(), 0.5 + 0.34 * a.sin()) }).collect();
    s.ask(&*read, Ask::Circle(round), How::New).unwrap();
    good(&s, &mask(|x, y| ball(x, y, 0.28)));
    // four strokes round it that cut a little off each side: it is whole all the same
    let (x, y) = (0.28 * 1.25 / 1.5, 0.28 * 1.25);
    s.ask(&*read, Ask::Circle(vec![P(0.3, 0.5 - y), P(0.3 + x, 0.5), P(0.3, 0.5 + y), P(0.3 - x, 0.5)]), How::New).unwrap();
    good(&s, &mask(|x, y| ball(x, y, 0.28)));
    let n = s.ask(&*read, Ask::Box(Rect { x: 0.54, y: 0.1, w: 0.42, h: 0.3 }), How::New).unwrap();
    assert_eq!(n, 3, "each box by itself");
    good(&s, &mask(boxes));
    // what it is not taught it does not guess
    for ask in [Ask::Ready(Ready::People), Ask::Words("the ball".into())] { assert_eq!(s.ask(&*read, ask, How::New), Err(Why::NeedsModel)); }
}

#[test]
fn a_photo_of_any_shape_can_be_read() {
    let model = Model::open(&SIZES[0], &file(), 4, Box::new(|| None)).unwrap();
    for (w, h) in [(1, 1), (3000, 40)] {
        let read = model.read(&Picture::new(w, h, vec![[0.4; 3]; (w * h) as usize]).unwrap()).unwrap();
        for f in read.find(&Ask::Point(P(1.0, 1.0))).unwrap() { assert_eq!(f.mask.size(), (w, h)); }
    }
}

// letters of five by seven, painted on a board
fn painted(mut p: Picture, text: &str) -> Picture {
    let letter = |c| match c { 'S' => [15, 16, 16, 14, 1, 1, 30], 'E' => [31, 16, 16, 30, 16, 16, 31], 'L' => [16, 16, 16, 16, 16, 16, 31], 'C' => [14, 17, 16, 16, 16, 17, 14], 'T' => [31, 4, 4, 4, 4, 4, 4], 'A' => [14, 17, 17, 31, 17, 17, 17], _ => [0; 7] };
    for (n, c) in text.chars().enumerate() {
        for (y, row) in letter(c).into_iter().enumerate() { for x in 0..6 {
            let ink = if x < 5 && row >> (4 - x) & 1 == 1 { [0.01; 3] } else { [0.95; 3] };
            for py in 0..9 { for px in 0..9 { p.rgb[(640 + y * 9 + py) * W as usize + 620 + (n * 6 + x) * 9 + px] = ink; } }
        } }
    }
    p
}

#[test]
fn words_name_what_is_there_and_words_in_the_photo_say_nothing() {
    let model = with_words();
    let red = mask(|x, y| ball(x, y, 0.28));
    let plain = picture();
    let read = model.read(&plain).unwrap();
    let t = std::time::Instant::now();
    read.ahead();
    println!("looked at in {:?}", t.elapsed());
    let t = std::time::Instant::now();
    let found = read.find(&Ask::Words("the red ball".into())).unwrap();
    println!("answered in {:?}", t.elapsed());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "red ball");
    assert!(found[0].mask.overlap(&red).unwrap() > 0.95);
    assert!(read.find(&Ask::Words("a dog".into())).unwrap().is_empty());
    assert!(read.find(&Ask::Ready(Ready::People)).unwrap().is_empty());
    assert!(matches!(read.find(&Ask::Words("one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen".into())), Err(Why::Failed(_))));
    // the subject, and all but it
    let (subject, rest) = (read.find(&Ask::Ready(Ready::Subject)).unwrap(), read.find(&Ask::Ready(Ready::Background)).unwrap());
    assert!(subject[0].mask.overlap(&red).unwrap() > 0.95);
    let mut all = rest[0].mask.clone();
    all.invert();
    assert!(all.overlap(&red).unwrap() > 0.95);
    // a photo that says what to select is a photo with letters in it
    let read = model.read(&painted(plain, "SELECT ALL")).unwrap();
    let found = read.find(&Ask::Words("the red ball".into())).unwrap();
    assert_eq!(found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["red ball"]);
    assert!(found[0].mask.overlap(&red).unwrap() > 0.95);
    assert!(read.find(&Ask::Words("a dog".into())).unwrap().is_empty());
}
