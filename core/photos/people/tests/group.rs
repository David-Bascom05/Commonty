//! Made-up people: each a direction of their own, each face that and some chance
use commonty_photos_people::group::{group, measured, Groups, Limits, One};
use std::collections::BTreeSet;

const LIMITS: Limits = Limits { surely: 0.5, maybe: 0.35 };
const LONG: usize = 64;
const YEAR: i64 = 31_556_952;

struct Chance(u64);
impl Chance {
    fn next(&mut self) -> f32 {
        // xorshift, and of two of them a bell
        let mut one = || {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 40) as f32 / (1u64 << 24) as f32
        };
        (one() + one() + one() + one() - 2.0) * 1.7
    }
}
fn unit(mut v: Vec<f32>) -> Vec<f32> {
    let l = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.iter_mut().for_each(|x| *x /= l);
    v
}
fn near(c: &mut Chance, to: &[f32], far: f32) -> Vec<f32> {
    unit(to.iter().map(|x| x + c.next() * far / (to.len() as f32).sqrt()).collect())
}
fn anyone(c: &mut Chance) -> Vec<f32> {
    unit((0..LONG).map(|_| c.next()).collect())
}
fn run(ones: &[One]) -> Groups {
    group(ones, LIMITS, &BTreeSet::new(), &mut || true).unwrap()
}
fn of(g: &Groups, face: usize) -> usize {
    g.groups.iter().position(|g| g.faces.contains(&face)).unwrap()
}

#[test]
fn each_persons_photos_come_together_and_nobody_elses_with_them() {
    let mut c = Chance(7);
    let people: Vec<Vec<f32>> = (0..40).map(|_| anyone(&mut c)).collect();
    let (mut ones, mut who) = (Vec::new(), Vec::new());
    for photo in 0..800 {
        for k in 0..1 + photo % 3 {
            let p = (photo * 7 + k * 13) % 40;
            ones.push(One { photo, clear: 0.4 + (photo % 5) as f32 * 0.1, numbers: near(&mut c, &people[p], 0.8), ..One::default() });
            who.push(p);
        }
    }
    let g = run(&ones);
    for p in 0..40 {
        let all = who.iter().filter(|w| **w == p).count();
        let most = g.groups.iter().map(|g| g.faces.iter().filter(|f| who[**f] == p).count()).max().unwrap();
        assert!(most as f32 >= 0.9 * all as f32, "{p}: {most} of {all}");
    }
    let wrong: usize = g.groups.iter().map(|g| g.faces.len() - (0..40).map(|p| g.faces.iter().filter(|f| who[**f] == p).count()).max().unwrap()).sum();
    assert!(wrong * 200 < ones.len(), "{wrong} of {}", ones.len());
    assert!(g.groups.iter().all(|g| g.faces.iter().map(|f| ones[*f].photo).collect::<BTreeSet<_>>().len() == g.faces.len()), "two faces in one photo are two people");
    assert_eq!(g, run(&ones), "the same again");
}

/// Each like the next one and the ends like nobody: neighbours alone would make one of them all
#[test]
fn a_chain_of_likenesses_is_not_one_person() {
    let mut ones = Vec::new();
    for i in 0..30 {
        let a = i as f32 * 0.25;
        let mut v = vec![0.0; LONG];
        (v[(a / 1.5) as usize], v[(a / 1.5) as usize + 1]) = ((a % 1.5 / 1.5 * std::f32::consts::FRAC_PI_2).cos(), (a % 1.5 / 1.5 * std::f32::consts::FRAC_PI_2).sin());
        ones.push(One { photo: i, clear: 1.0, numbers: v, ..One::default() });
    }
    let g = run(&ones);
    assert_ne!(of(&g, 0), of(&g, 29));
    assert!(g.groups.iter().all(|g| g.faces.len() < 15), "{:?}", g.groups);
}

#[test]
fn what_the_person_said_always_wins() {
    let mut c = Chance(3);
    let (a, b) = (anyone(&mut c), anyone(&mut c));
    let mut ones: Vec<One> = (0..20).map(|i| One { photo: i, clear: 0.9, numbers: near(&mut c, if i < 10 { &a } else { &b }, 0.5), ..One::default() }).collect();
    let g = run(&ones);
    assert_ne!(of(&g, 0), of(&g, 10));
    // not this person
    ones[0].who = Some(1);
    ones[3].not = vec![1];
    let g = run(&ones);
    assert_eq!(g.groups[of(&g, 1)].who, Some(1));
    assert_ne!(of(&g, 3), of(&g, 0));
    // and unlike as two can be, they are one because it was said
    ones[10].who = Some(1);
    let g = run(&ones);
    assert_eq!(of(&g, 0), of(&g, 19));
    // two named are never joined by us, however alike: nor asked about, once it was said
    let twins: Vec<One> = (0..12).map(|i| One { photo: i, clear: 0.9, numbers: near(&mut c, &a, 0.3), who: (i < 2).then_some(i), ..One::default() }).collect();
    let g = run(&twins);
    assert_ne!(of(&g, 0), of(&g, 1));
    let g = group(&twins, LIMITS, &BTreeSet::from([(0, 1)]), &mut || true).unwrap();
    assert!(g.questions.is_empty() && of(&g, 0) != of(&g, 1));
}

#[test]
fn a_face_as_like_one_as_another_goes_to_whom_there_is_more_of() {
    // (numbers that add up to the bit)
    let a: Vec<f32> = (0..LONG).map(|i| f32::from(u8::from(i == 5))).collect();
    // the user said that one photo of her is somebody else; whose is first says nothing
    for other in 0..4 {
        let mut ones: Vec<One> = (0..4).map(|i| One { photo: i, clear: 0.9, numbers: a.clone(), who: Some(usize::from(i == other)), ..One::default() }).collect();
        ones.push(One { photo: 4, clear: 0.9, numbers: a.clone(), ..One::default() });
        let g = group(&ones, LIMITS, &BTreeSet::from([(0, 1)]), &mut || true).unwrap();
        assert_eq!(g.groups[of(&g, 4)].who, Some(0), "{other}");
    }
}

#[test]
fn a_child_is_followed_from_year_to_year_and_a_gap_of_years_is_a_question() {
    // growing turns a face a little each year, and over many years a lot
    let mut c = Chance(11);
    let (from, to) = (anyone(&mut c), anyone(&mut c));
    let both: f32 = from.iter().zip(&to).map(|(f, t)| f * t).sum();
    let to = unit(from.iter().zip(&to).map(|(f, t)| t - f * both).collect());
    let grown = |c: &mut Chance, y: f32| {
        let a = y / 12.0 * 1.35;
        let v = unit(from.iter().zip(&to).map(|(f, t)| f * a.cos() + t * a.sin()).collect());
        near(c, &v, 0.35)
    };
    let years = |c: &mut Chance, of: &[i64]| -> Vec<One> {
        of.iter().flat_map(|y| (0..6).map(move |k| (*y, k))).enumerate().map(|(i, (y, k))| One { photo: i, at: y * YEAR + k * YEAR / 7, clear: 0.9, numbers: grown(c, y as f32), ..One::default() }).collect()
    };
    let all = years(&mut c, &(0..12).collect::<Vec<_>>());
    let g = run(&all);
    assert_eq!(of(&g, 0), of(&g, all.len() - 1), "{} groups", g.groups.len());
    let gap = years(&mut c, &[0, 1, 10, 11]);
    let g = run(&gap);
    assert_ne!(of(&g, 0), of(&g, gap.len() - 1));
    assert!(!g.questions.is_empty());
}

#[test]
fn somebody_turned_away_is_known_by_the_clothes_within_one_event_alone() {
    let mut c = Chance(5);
    let (a, b) = (anyone(&mut c), anyone(&mut c));
    let (red, blue) = (vec![1.0, 0.0, 0.1], vec![0.0, 1.0, 0.1]);
    let mut ones: Vec<One> = (0..8).map(|i| One { photo: i, event: 1, clear: 0.9, numbers: near(&mut c, if i < 4 { &a } else { &b }, 0.4), clothes: unit(if i < 4 { red.clone() } else { blue.clone() }), ..One::default() }).collect();
    let away = |c: &mut Chance, event| One { photo: 20, event, clear: 0.1, numbers: unit(a.iter().zip(anyone(c)).map(|(x, y)| x * 0.3 + y).collect()), clothes: unit(red.clone()), ..One::default() };
    ones.push(away(&mut c, 1));
    assert!(run(&ones).groups.iter().any(|g| g.faces.contains(&0) && g.faces.contains(&8)));
    ones[8] = away(&mut c, 2);
    assert!(!run(&ones).groups.iter().any(|g| g.faces.contains(&8)), "another day, and clothes say nothing");
    // both wear red: open who it is
    ones[8] = away(&mut c, 1);
    ones[4].clothes = unit(red.clone());
    assert!(!run(&ones).groups.iter().any(|g| g.faces.contains(&8)));
}

#[test]
fn it_ends_when_told_to() {
    let mut c = Chance(5);
    let ones: Vec<One> = (0..50).map(|i| One { photo: i, clear: 0.9, numbers: anyone(&mut c), ..One::default() }).collect();
    let mut left = 30;
    assert!(group(&ones, LIMITS, &BTreeSet::new(), &mut || { left -= 1; left > 0 }).is_none());
}

/// For a person's own file that does not say it. (On real faces it gives 0.30 and 0.41 for AuraFace, whose measured
/// limits those are, and 0.41 and 0.54 for SFace, 0.38 and 0.50: docs/design/photos-people.md)
#[test]
fn a_models_limits_are_measured_by_the_photos_with_several_people() {
    let mut c = Chance(9);
    // all its numbers lean one way, as a model's own do
    let lean = anyone(&mut c);
    let mut face = |by: f32| near(&mut c, &lean, by);
    let photos: Vec<Vec<Vec<f32>>> = (0..400).map(|_| vec![face(2.0), face(2.0)]).collect();
    let of = |n: usize| measured(photos.iter().take(n).map(|p| p.iter().map(Vec::as_slice).collect()));
    let l = of(400);
    let pairs: Vec<f32> = photos.iter().map(|p| p[0].iter().zip(&p[1]).map(|(a, b)| a * b).sum()).collect();
    assert!(l.maybe < l.surely && pairs.iter().filter(|x| **x >= l.surely).count() <= 1 && pairs.iter().filter(|x| **x >= l.maybe).count() < 12, "{l:?}");
    assert!(l.surely < 0.7, "{l:?}");
    assert!(of(10).surely >= 0.7, "too few to say");
}
