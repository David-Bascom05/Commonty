//! OWLv2 through our layer, held to what the published Python code answers for the same made-up picture and words (made
//! once with transformers 5.27).
use commonty_ai_engine::owl::{Owl, Pieces, Seen, Thing, LONG};
use commonty_ai_engine::Error;
mod common;
use common::{alone, owl_model, owl_pieces};

// a red ball with a yellow spot and a blue box on a pale wall
fn picture(side: usize) -> Vec<[f32; 3]> {
    (0..side * side).map(|i| {
        let (u, v) = (((i % side) as f32 + 0.5) / side as f32, ((i / side) as f32 + 0.5) / side as f32);
        let far = (u - 0.35).hypot(v - 0.5);
        if far <= 0.06 { [0.95, 0.85, 0.2] } else if far <= 0.2 { [0.8, 0.15, 0.1] } else if (u - 0.78).abs() <= 0.09 && (v - 0.3).abs() <= 0.12 { [0.1, 0.25, 0.7] } else { [0.45 + 0.2 * v, 0.5 + 0.2 * v, 0.6 + 0.1 * v] }
    }).collect()
}
fn line(pieces: &[i32]) -> ([i32; LONG], usize) {
    let mut ids = [0; LONG];
    ids[0] = 49406;
    ids[1..=pieces.len()].copy_from_slice(pieces);
    ids[pieces.len() + 1] = 49407;
    (ids, pieces.len() + 1)
}
fn best(all: &[Thing]) -> Thing { *all.iter().max_by(|a, b| a.sure.total_cmp(&b.sure)).unwrap() }

// at the size it was taught with, as the published code says; at a smaller one that code makes the boxes too large (see
// `look`), and they are held to where the things are
type Find = (f32, [f32; 4]);
const WANT: [(usize, [Find; 2], f32); 2] = [
    (960, [(0.3259, [0.1493, 0.2974, 0.5522, 0.6999]), (0.1456, [0.6909, 0.1792, 0.8722, 0.421])], 0.01),
    (640, [(0.3649, [0.15, 0.3, 0.55, 0.7]), (0.1046, [0.69, 0.18, 0.87, 0.42])], 0.01),
];

#[test]
fn it_answers_as_the_published_code_does() {
    let _one = alone();
    let owl = Owl::open(&owl_model(), 4).unwrap();
    // "a red ball", "a blue box", "a dog"
    let words = [&[320, 736, 1069][..], &[320, 1746, 2063], &[320, 1929]].map(|p| { let (ids, last) = line(p); owl.words(&ids, last).unwrap() });
    let same = |seen: &Seen, want: [(f32, [f32; 4]); 2], dog: f32, near: f32| {
        for (w, (sure, at)) in words.iter().zip(want) {
            let b = best(&seen.named(w).unwrap());
            println!("{b:?}");
            assert!((b.sure - sure).abs() < 0.002, "{b:?} is not {sure}");
            assert!(b.at.iter().zip(at).all(|(a, w)| (a - w).abs() < near), "{b:?} is not at {at:?}");
        }
        assert!(best(&seen.named(&words[2]).unwrap()).sure < dog);
    };
    for (side, want, dog) in WANT {
        let t = std::time::Instant::now();
        let seen = owl.look(&picture(side), side, side).unwrap();
        println!("read at {side} in {:?}", t.elapsed());
        same(&seen, want, dog, if side == 960 { 0.002 } else { 0.015 });
    }
}

// a picture that is not square, and no whole number of patches: its upper two thirds, all in the place they have there
#[test]
fn a_wide_picture_is_read_as_it_is() {
    let _one = alone();
    let owl = Owl::open(&owl_model(), 4).unwrap();
    let (ids, last) = line(&[320, 1746, 2063]);
    let b = best(&owl.look(&picture(760)[..760 * 510], 760, 510).unwrap().named(&owl.words(&ids, last).unwrap()).unwrap());
    let foot = 760.0 / 510.0;
    assert!(b.sure > 0.08 && b.at.iter().zip([0.69, 0.18 * foot, 0.87, 0.42 * foot]).all(|(a, w)| (a - w).abs() < 0.02), "{b:?}");
}

#[test]
fn what_it_cannot_take_is_refused() {
    let _one = alone();
    assert_eq!(Owl::open(std::path::Path::new("/nonexistent"), 1).err(), Some(Error::Model));
    // a file that ends early
    let short = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(short.path(), &std::fs::read(owl_model()).unwrap()[..1 << 20]).unwrap();
    assert_eq!(Owl::open(short.path(), 1).err(), Some(Error::Model));
    let owl = Owl::open(&owl_model(), 4).unwrap();
    for (n, w, h) in [(10, 256, 256), (64 * 64, 64, 64), (1100 * 8, 1100, 8), (0, 256, 0), (0, 0, 0)] { assert!(owl.look(&vec![[0.5; 3]; n], w, h).is_err()); }
    assert!(owl.look(&vec![[f32::NAN; 3]; 256 * 256], 256, 256).is_err());
    let (ids, last) = line(&[1929]);
    assert!(owl.words(&ids, LONG).is_err());
    for bad in [-1, 49408] { let mut b = ids; b[1] = bad; assert!(owl.words(&b, last).is_err()); }
    let seen = owl.look(&picture(256), 256, 256).unwrap();
    assert!(seen.named(&[0.0; 3]).is_err());
}

// the same pieces as the published code cuts
const PIECES: [(&str, &[i32]); 6] = [
    ("a red ball", &[320, 736, 1069]),
    ("A photo of  the Neighbour's bicycle", &[320, 1125, 539, 518, 23719, 568, 11652]),
    ("they're 25 cars?", &[889, 982, 273, 276, 3346, 286]),
    ("café, 红色的球", &[15304, 267, 163, 118, 95, 164, 231, 110, 163, 248, 226, 163, 238, 481]),
    ("skateboarder's e-scooter #7", &[13740, 37414, 568, 324, 268, 14199, 652, 258, 278]),
    ("ÅNGSTRÖM 𝔘 🙂", &[23176, 10352, 807, 7255, 332, 6874, 242, 502, 14860]),
];

#[test]
fn words_are_cut_as_the_model_learned_them() {
    let p = Pieces::new(&std::fs::read_to_string(owl_pieces()).unwrap()).unwrap();
    for (words, want) in PIECES { assert_eq!(p.line(words), Some(line(want)), "{words}"); }
    assert_eq!(p.line(&"a b c d e f g h ".repeat(2)), None);
    assert!(Pieces::new("#version\na b\n").is_err());
}
