//! SAM 2.1 through our layer, held to what Meta's own code answers for the
//! same made-up picture (made once with facebookresearch/sam2 at 2b90b9f).
use commonty_ai_engine::sam::{Answer, Sam, Say, MASK, SIDE};
use commonty_ai_engine::Error;
mod common;
use common::{alone, sam_model};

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

#[test]
fn it_answers_as_metas_own_code_does() {
    let _one = alone();
    let sam = Sam::open(&sam_model(), 4).unwrap();
    let t = std::time::Instant::now();
    let seen = sam.look(&picture()).unwrap();
    println!("read in {:?}", t.elapsed());
    let t = std::time::Instant::now();
    let tap = seen.ask(&[(0.35, 0.62, Say::This)], None).unwrap();
    println!("answered in {:?}", t.elapsed());
    let near = |a: &[Answer], want: [f32; 3]| for (a, w) in a.iter().zip(want) { assert!((a.sure - w).abs() < 0.002, "{} is not {w}", a.sure); };
    near(&tap.three, [0.5692, 0.9475, 0.9946]);
    assert!((tap.one.sure - 0.9922).abs() < 0.002);
    assert!(overlap(&tap.three[2], |u, v| ball(u, v, 0.2)) > 0.99);
    // without the spot
    let two = [(0.35, 0.62, Say::This), (0.35, 0.5, Say::Not)];
    near(&seen.ask(&two, None).unwrap().three, [0.8174, 0.8009, 0.9937]);
    let round = seen.ask(&[(0.66, 0.15, Say::From), (0.9, 0.45, Say::To)], None).unwrap();
    near(&round.three, [0.9791, 0.9825, 0.9891]);
    assert!(overlap(&round.one, boxed) > 0.97);
    // an earlier answer is gone on from
    let again = seen.ask(&two, Some(&tap.three[2].mask)).unwrap();
    assert!(overlap(&again.one, |u, v| ball(u, v, 0.2) && !ball(u, v, 0.06)) > 0.95);
    // the model may be let go before what it read
    drop(sam);
    assert_eq!(seen.ask(&[(0.35, 0.62, Say::This)], None).unwrap(), tap);
}

#[test]
fn what_it_cannot_take_is_refused() {
    let _one = alone();
    assert_eq!(Sam::open(std::path::Path::new("/nonexistent.pt"), 1).err(), Some(Error::Model));
    // a file that ends early
    let whole = std::fs::read(sam_model()).unwrap();
    let short = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(short.path(), &whole[..whole.len() / 2]).unwrap();
    assert_eq!(Sam::open(short.path(), 1).err(), Some(Error::Model));
    let sam = Sam::open(&sam_model(), 4).unwrap();
    assert!(sam.look(&[[0.5; 3]; 10]).is_err());
    assert!(sam.look(&vec![[f32::NAN; 3]; SIDE * SIDE]).is_err());
    let seen = sam.look(&picture()).unwrap();
    let ok = (0.5, 0.5, Say::This);
    for bad in [vec![], vec![ok; 65], vec![(1.5, 0.5, Say::This)], vec![(f32::NAN, 0.5, Say::This)]] { assert!(seen.ask(&bad, None).is_err()); }
    assert!(seen.ask(&[ok], Some(&[0.0; 9])).is_err());
    // numbers that are none are taken as not known
    seen.ask(&[ok], Some(&vec![f32::NAN; MASK * MASK])).unwrap();
}
