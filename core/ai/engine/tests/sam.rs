//! SAM 2.1 through our layer, held to what Meta's own code answers for the
//! same made-up picture (made once with facebookresearch/sam2 at 2b90b9f).
use commonty_ai_engine::sam::{Answer, Sam, Say, Size, MASK, SIDE, SIZES};
use commonty_ai_engine::Error;
mod common;
use common::{alone, pinned, sam_base_model, sam_model};

// a red ball with a yellow spot and a blue box on a pale wall
fn picture() -> Vec<[f32; 3]> {
    (0..SIDE * SIDE).map(|i| {
        let (u, v) = (((i % SIDE) as f32 + 0.5) / SIDE as f32, ((i / SIDE) as f32 + 0.5) / SIDE as f32);
        if ball(u, v, 0.06) { [0.95, 0.85, 0.2] } else if ball(u, v, 0.2) { [0.8, 0.15, 0.1] } else if boxed(u, v) { [0.1, 0.25, 0.7] } else { [0.45 + 0.2 * v, 0.5 + 0.2 * v, 0.6 + 0.1 * v] }
    }).collect()
}
fn ball(u: f32, v: f32, r: f32) -> bool { (u - 0.35).hypot(v - 0.5) <= r }
fn boxed(u: f32, v: f32) -> bool { (u - 0.78).abs() <= 0.09 && (v - 0.3).abs() <= 0.12 }

fn overlap(a: &Answer, thing: impl Fn(f32, f32) -> bool) -> f32 {
    let (mut both, mut either) = (0, 0);
    for (i, &m) in a.mask.iter().enumerate() {
        let t = thing(((i % MASK) as f32 + 0.5) / MASK as f32, ((i / MASK) as f32 + 0.5) / MASK as f32);
        both += u32::from(m > 0.0 && t);
        either += u32::from(m > 0.0 || t);
    }
    both as f32 / either as f32
}

// what Meta's code says of a tap on the ball, of one without its spot, and of a box round the blue one
// what Meta's code says, and how much of the ball its largest answer is at least
struct Meta { ball: f32, tap: [f32; 3], one: f32, two: [f32; 3], round: [f32; 3] }

fn answers_as(size: &Size, file: &std::path::Path, meta: &Meta) {
    let sam = Sam::open(size, file, 4).unwrap();
    let t = std::time::Instant::now();
    let seen = sam.look(&picture()).unwrap();
    println!("{}: read in {:?}", size.name, t.elapsed());
    let t = std::time::Instant::now();
    let tap = seen.ask(&[(0.35, 0.62, Say::This)], None).unwrap();
    println!("answered in {:?}", t.elapsed());
    let near = |a: &[Answer], want: [f32; 3]| for (a, w) in a.iter().zip(want) { assert!((a.sure - w).abs() < 0.002, "{} is not {w}", a.sure); };
    near(&tap.three, meta.tap);
    assert!((tap.one.sure - meta.one).abs() < 0.002);
    assert!(overlap(&tap.three[2], |u, v| ball(u, v, 0.2)) > meta.ball);
    // without the spot
    let two = [(0.35, 0.62, Say::This), (0.35, 0.5, Say::Not)];
    near(&seen.ask(&two, None).unwrap().three, meta.two);
    let round = seen.ask(&[(0.66, 0.15, Say::From), (0.9, 0.45, Say::To)], None).unwrap();
    near(&round.three, meta.round);
    assert!(overlap(&round.one, boxed) > 0.97);
    // an earlier answer is gone on from
    let again = seen.ask(&two, Some(&tap.three[2].mask)).unwrap();
    assert!(overlap(&again.one, |u, v| ball(u, v, 0.2) && !ball(u, v, 0.06)) > 0.95);
    // the model may be let go before what it read
    drop(sam);
    assert_eq!(seen.ask(&[(0.35, 0.62, Say::This)], None).unwrap(), tap);
}

#[test]
fn it_answers_as_metas_own_code_does() {
    let _one = alone();
    answers_as(&SIZES[0], &sam_model(), &Meta { tap: [0.5692, 0.9475, 0.9946], one: 0.9922, ball: 0.99, two: [0.8174, 0.8009, 0.9937], round: [0.9791, 0.9825, 0.9891] });
}

#[test]
fn so_does_a_larger_one() {
    let _one = alone();
    answers_as(&SIZES[1], &sam_base_model(), &Meta { tap: [0.8832, 0.9409, 0.9896], one: 0.9879, ball: 0.99, two: [0.9445, 0.9382, 0.9927], round: [0.9741, 0.9743, 0.9949] });
}
// by hand, as its file is large: cargo test -p commonty-ai-engine --test sam -- --ignored
#[test]
#[ignore = "fetches 898 MB"]
fn and_the_largest() {
    let _one = alone();
    let file = pinned("COMMONTY_TEST_SAM_LARGE_MODEL", "sam2.1_hiera_large.pt", SIZES[2].url, SIZES[2].sha256);
    answers_as(&SIZES[2], &file, &Meta { tap: [0.593, 0.6099, 0.9942], one: 0.989, ball: 0.94, two: [0.9799, 0.9704, 0.9944], round: [0.8902, 0.9734, 0.9909] });
}


#[test]
fn what_it_cannot_take_is_refused() {
    let _one = alone();
    assert_eq!(Sam::open(&SIZES[0], std::path::Path::new("/nonexistent.pt"), 1).err(), Some(Error::Model));
    // a file that ends early
    let whole = std::fs::read(sam_model()).unwrap();
    let short = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(short.path(), &whole[..whole.len() / 2]).unwrap();
    assert_eq!(Sam::open(&SIZES[0], short.path(), 1).err(), Some(Error::Model));
    let sam = Sam::open(&SIZES[0], &sam_model(), 4).unwrap();
    assert!(sam.look(&[[0.5; 3]; 10]).is_err());
    assert!(sam.look(&vec![[f32::NAN; 3]; SIDE * SIDE]).is_err());
    let seen = sam.look(&picture()).unwrap();
    let ok = (0.5, 0.5, Say::This);
    for bad in [vec![], vec![ok; 65], vec![(1.5, 0.5, Say::This)], vec![(f32::NAN, 0.5, Say::This)]] { assert!(seen.ask(&bad, None).is_err()); }
    assert!(seen.ask(&[ok], Some(&[0.0; 9])).is_err());
    // numbers that are none are taken as not known
    seen.ask(&[ok], Some(&vec![f32::NAN; MASK * MASK])).unwrap();
}
