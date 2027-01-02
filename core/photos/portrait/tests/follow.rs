//! People followed through made-up films: what is said of them is steadier
//! than what was found, goes along with them, and nobody is taken for another.
use commonty_photos_core::found::{At, Found};
use commonty_photos_portrait::follow::{small, Follow, Here, AHEAD};
use commonty_photos_testing::madeup::{make, Look};

const FACE: usize = 468;
// a number between -1 and 1, always the same for the same place
fn chance(n: u32) -> f32 { let mut h = n.wrapping_mul(0x9e37_79b1) ^ 0x5bd1_e995; h ^= h >> 15; h = h.wrapping_mul(0x85eb_ca6b); h ^= h >> 13; (h & 0xffff) as f32 / 32767.5 - 1.0 }
// what a model would say: each point a little off, and all of them together
fn shaken(mut f: Found, n: u32, by: f32) -> Found {
    for (k, p) in f.people.iter_mut().enumerate() {
        let all = At { x: chance(n * 7 + k as u32) * by * 0.5, y: chance(n * 11 + 3 + k as u32) * by * 0.5 };
        if let Some(face) = &mut p.face { for (i, a) in face.at.iter_mut().enumerate() { a.x += all.x + chance(n * 977 + i as u32 * 2) * by; a.y += all.y + chance(n * 977 + i as u32 * 2 + 1) * by; } }
    }
    f
}
fn grey(v: u8) -> Vec<f32> { small(64, 48, &vec![v; 64 * 48 * 3]) }
fn followed(all: Vec<(Found, Vec<f32>)>) -> Vec<Vec<Here>> {
    let (mut f, mut out, n) = (Follow::new(1.25), Vec::new(), all.len());
    for (i, (found, s)) in all.into_iter().enumerate() { let look = f.wants(&s); f.add(look.then_some(found), s); while let Some(h) = f.take(false) { out.push(h); } assert_eq!(out.len(), (i + 1).saturating_sub(AHEAD)); }
    while let Some(h) = f.take(true) { out.push(h); }
    assert_eq!(out.len(), n);
    out
}
fn at(x: f32, y: f32, l: Look) -> Found { make(&Look { at: At { x, y }, width: 240, height: 300, scale: 7.0, ..l }).found }

#[test]
fn what_is_said_is_steadier_and_goes_along() {
    // somebody who nods, sways and comes nearer
    let truth: Vec<Found> = (0..40).map(|n| { let t = n as f32 / 30.0; at(0.5 + 0.08 * (t * 4.0).sin(), 0.42 + 0.03 * (t * 7.0).cos(), Look { lean: 8.0 * (t * 5.0).sin(), turn: 10.0 * (t * 3.0).sin(), ..Look::default() }) }).collect();
    // (as far as the models were measured to be off: half a hundredth of a face)
    let by = 0.0009;
    let found: Vec<Found> = truth.iter().enumerate().map(|(n, f)| shaken(f.clone(), n as u32, by)).collect();
    let got = followed(found.iter().map(|f| (f.clone(), grey(90))).collect());
    let pts = |f: &Found| f.people[0].face.as_ref().unwrap().at.clone();
    // how far from the truth, and how much that jumps from one picture to the next
    let measure = |said: &dyn Fn(usize) -> Vec<At>| {
        let off: Vec<Vec<(f32, f32)>> = (0..40).map(|n| said(n).iter().zip(pts(&truth[n])).map(|(a, b)| (a.x - b.x, a.y - b.y)).collect()).collect();
        let far = off.iter().map(|o| o[..FACE].iter().map(|d| d.0.hypot(d.1)).sum::<f32>() / FACE as f32).sum::<f32>() / 40.0;
        let jump = off.windows(2).map(|w| (0..FACE).map(|i| (w[1][i].0 - w[0][i].0).hypot(w[1][i].1 - w[0][i].1)).sum::<f32>() / FACE as f32).sum::<f32>() / 39.0;
        (far, jump)
    };
    let (raw, now) = (measure(&|n| pts(&found[n])), measure(&|n| got[n][0].person.face.as_ref().unwrap().at.clone()));
    println!("off {:.5} > {:.5}, jumps {:.5} > {:.5}", raw.0, now.0, raw.1, now.1);
    assert!(now.1 < raw.1 * 0.4 && now.0 < raw.0);
    assert!(got.iter().all(|h| h.len() == 1 && h[0].number == 1 && h[0].sure == 1.0));
    for h in &got { Found { v: 1, people: vec![h[0].person.clone()] }.check().unwrap(); }
}

// an eye that shuts in three pictures is shut in the same ones
#[test]
fn what_moves_quickly_is_where_it_is() {
    let open = at(0.5, 0.42, Look::default());
    let shut = { let mut f = open.clone(); let a = &mut f.people[0].face.as_mut().unwrap().at; for (up, low) in [(159, 145), (158, 153), (160, 144)] { a[up] = a[low]; } f };
    let got = followed((0..20).map(|n| (if (8..12).contains(&n) { shut.clone() } else { open.clone() }, grey(90))).collect());
    let gap = |n: usize| { let a = &got[n][0].person.face.as_ref().unwrap().at; (a[159].y - a[145].y).abs() };
    println!("{:?}", (5..16).map(gap).collect::<Vec<_>>());
    assert!(gap(9) < gap(3) * 0.35 && gap(6) > gap(3) * 0.75 && gap(14) > gap(3) * 0.75);
}

#[test]
fn nobody_is_taken_for_another() {
    let (a, b) = (at(0.3, 0.42, Look::default()), at(0.72, 0.42, Look::default()));
    let both = |x: &Found, y: &Found| Found { v: 1, people: vec![x.people[0].clone(), y.people[0].clone()] };
    // one missed for three pictures is the same after them, and there in between
    let got = followed((0..20).map(|n| (if (8..11).contains(&n) { b.clone() } else { both(&a, &b) }, grey(90))).collect());
    assert!(got.iter().all(|h| h.iter().map(|h| h.number).collect::<Vec<_>>() == [1, 2] && h.iter().all(|h| h.sure == 1.0)));
    // one who leaves is let go a little at a time, and is somebody new when back
    let got = followed((0..40).map(|n| (if (12..25).contains(&n) { b.clone() } else { both(&a, &b) }, grey(90))).collect());
    let sure = |n: usize, who: u32| got[n].iter().find(|h| h.number == who).map(|h| h.sure);
    assert!(sure(4, 1) == Some(1.0) && sure(10, 1).unwrap() < 0.3 && sure(14, 1).is_none() && sure(25, 1).is_none());
    assert!(sure(26, 3).unwrap() < 0.3 && sure(39, 3) == Some(1.0) && (0..40).all(|n| sure(n, 2) == Some(1.0)));
    // at a cut everybody is new, at their whole strength from its first picture
    let got = followed((0..20).map(|n| (a.clone(), grey(if n < 11 { 40 } else { 160 }))).collect());
    assert!(got[10][0].number == 1 && got[11][0].number == 2 && got.iter().all(|h| h[0].sure == 1.0));
}
