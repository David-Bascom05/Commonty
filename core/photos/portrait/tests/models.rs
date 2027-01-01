//! The models on made-up people of every skin tone: each found, each point
//! where it truly is, and nobody where nobody is. And the reader of them: the
//! numbers Google's own runtime gives, and files that are not what they say.
mod common;
use commonty_photos_core::found::{At, Found, Part};
use commonty_photos_portrait::find::{Finder, Models, Seen};
use commonty_photos_testing::madeup::{make, Look, Made, EYES, LIPS, OVAL};
use commonty_photos_portrait::models::{within, ALL};
use commonty_photos_portrait::net::Net;
use std::sync::OnceLock;

fn models() -> &'static Models {
    static M: OnceLock<Models> = OnceLock::new();
    M.get_or_init(|| { let f = common::files(); Models::read([&f[0], &f[1], &f[2], &f[3]]).unwrap() })
}
fn find(m: &Made) -> Found { models().find(&Seen { w: m.width, h: m.height, rgb: &m.rgb }).unwrap() }

// how far some points are from where they truly are, in parts of the eyes' distance
fn off(found: &Found, truth: &Found, m: &Made, ids: &[usize]) -> f32 {
    let px = |p: At| (p.x * m.width as f32, p.y * m.height as f32);
    let far = |a: At, b: At| { let (a, b) = (px(a), px(b)); (a.0 - b.0).hypot(a.1 - b.1) };
    let (f, t) = (found.people[0].face.as_ref().unwrap(), truth.people[0].face.as_ref().unwrap());
    ids.iter().map(|&i| far(f.at[i], t.at[i])).sum::<f32>() / ids.len() as f32 / far(t.at[468], t.at[473])
}

#[test]
fn a_face_of_every_tone_is_found_where_it_is() {
    let mut said = String::new();
    for tone in 1..=10 {
        let m = make(&Look { tone, scale: 16.0, width: 512, height: 640, ..Look::default() });
        let f = find(&m);
        f.check().unwrap();
        assert_eq!(f.people.len(), 1, "tone {tone}");
        let eyes: Vec<usize> = EYES.concat();
        let (e, l, o, i) = (off(&f, &m.found, &m, &eyes), off(&f, &m.found, &m, &LIPS), off(&f, &m.found, &m, &OVAL), off(&f, &m.found, &m, &[468, 473]));
        // what of the true skin and hair is found as that, and how much else is
        let same = |part| {
            let (a, b) = (&f.people[0].face.as_ref().unwrap().round, &m.found.people[0].face.as_ref().unwrap().round);
            let (pa, pb, aspect) = (a.part(part), b.part(part), m.height as f32 / m.width as f32);
            let at = |r: &commonty_photos_core::found::Area, v: &[f32], p: At| { let q = r.within(p, aspect); if !(0.0..1.0).contains(&q.x) || !(0.0..1.0).contains(&q.y) { return 0.0 } v[(q.y * r.side as f32) as usize * r.side + (q.x * r.side as f32) as usize] };
            let (mut both, mut any) = (0.0, 0.0);
            for y in 0..100 { for x in 0..100 { let p = At { x: x as f32 / 100.0, y: y as f32 / 100.0 }; let (u, v) = (at(a, &pa, p), at(b, &pb, p)); both += u.min(v); any += u.max(v); } }
            both / any
        };
        let (skin, hair) = (same(Part::Face), same(Part::Hair));
        said += &format!("tone {tone}: eyes {e:.3} lips {l:.3} outline {o:.3} irises {i:.3}, skin {skin:.2} hair {hair:.2}\n");
        assert!(e < 0.04 && l < 0.04 && o < 0.13 && i < 0.03, "{said}");
        // as well for the darkest as for the lightest, though the model of parts alone sees nothing of the dark ones
        assert!(skin > 0.7, "{said}");
    }
    println!("{said}");
}

#[test]
fn people_go_by_place_from_the_left_and_nobody_is_found_where_nobody_is() {
    // two made-up pictures beside each other
    let a = make(&Look { tone: 8, scale: 12.0, width: 400, height: 480, ..Look::default() });
    let b = make(&Look { tone: 2, scale: 12.0, width: 400, height: 480, turn: 12.0, ..Look::default() });
    let rgb: Vec<u8> = a.rgb.chunks_exact(1200).zip(b.rgb.chunks_exact(1200)).flat_map(|(a, b)| [a, b].concat()).collect();
    let f = models().find(&Seen { w: 800, h: 480, rgb: &rgb }).unwrap();
    let noses: Vec<f32> = f.people.iter().filter_map(|p| p.face.as_ref()).map(|f| f.at[1].x).collect();
    assert_eq!(noses.len(), 2);
    assert!(noses[0] < 0.5 && noses[1] > 0.5, "{noses:?}");
    // found again it is the same, and what is kept says nothing but places
    assert_eq!(models().find(&Seen { w: 800, h: 480, rgb: &rgb }).unwrap(), f);
    let wall: Vec<u8> = (0..320 * 240 * 3).map(|i| if i / 3 % 320 % 40 < 3 { 60 } else { 180 }).collect();
    assert!(models().find(&Seen { w: 320, h: 240, rgb: &wall }).unwrap().people.is_empty());
    for (w, h) in [(0, 0), (320, 241), (9000, 1)] { assert!(models().find(&Seen { w, h, rgb: &wall }).is_err()); }
}

// threat: a model is a file checked against its hash
#[test]
fn a_model_that_is_not_the_file_it_should_be_is_not_read() {
    let f = common::files();
    for i in 0..4 {
        let mut g = f.clone();
        let mid = g[i].len() / 2;
        g[i][mid] ^= 1;
        let e = Models::read([&g[0], &g[1], &g[2], &g[3]]).err().unwrap();
        assert!(e.contains(ALL[i].name), "{e}");
    }
}

#[test]
fn a_foreign_file_is_refused_and_never_runs_away() {
    let f = common::files();
    let small = within(&f[1], "face_detector.tflite").unwrap();
    assert!(within(&f[1], "nothing").is_err() && within(b"PK", "x").is_err());
    assert!(Net::read(b"").is_err() && Net::read(b"\0\0\0\0TFL3").is_err());
    for n in (0..small.len()).step_by(small.len() / 300) { let _ = Net::read(&small[..n]); }
    // bytes changed where it says what it is: refused, or a model that still runs
    let input = vec![0.5; 128 * 128 * 3];
    let mut ran = 0;
    for n in 0..1200u32 {
        let mut b = small.to_vec();
        for k in 0..3u32 { let h = (n * 3 + k).wrapping_mul(0x9e37_79b1); let at = if n % 2 == 0 { b.len() - 1 - (h as usize >> 8) % 30_000 } else { (h as usize >> 8) % 4_000 }; b[at] = (h >> 3) as u8; }
        if let Ok(net) = Net::read(&b) { if ran < 25 && net.input() == [1, 128, 128, 3] { let _ = net.run(&input); ran += 1; } }
    }
    for n in (0..f[3].len()).step_by(f[3].len() / 200) { let _ = within(&f[3][..n], "pose_detector.tflite"); }
}

// each model on one made-up input, beside what Google's LiteRT 2.5.1 gives
#[allow(clippy::type_complexity, clippy::approx_constant)]
const REFERENCE: [(&str, &[&[f32]]); 6] = [
    ("blaze_face_full_range", &[&[-2.7729, -19.8480, 2.8667, 16.9181, 74.6240], &[-8.8442, -5.0124, -5.0300, -6.4829, -5.7217]]),
    ("face_detector", &[&[0.5395, 38.3464, 2.9630, -4.0377, -10.4386], &[-4.7270, -3.3169, -4.0909, -1.5466, -3.7103]]),
    ("face_landmarks_detector", &[&[99.2697, 195.7386, 82.3501, -4.0458, 144.9648], &[-29.0721], &[0.0]]),
    ("selfie_multiclass", &[&[2.7586, 0.6007, -1.2337, -1.0630, -1.4235]]),
    ("pose_detector", &[&[-1.3382, -8.8255, 18.7943, 5.0918, -4.2485], &[-71.7735, -55.4103, -6.3588, -40.6897, -272.4435]]),
    ("pose_landmarks_detector", &[&[141.5535, -1.4083, -0.7854, -8.9080, 212.1645], &[0.0060], &[-74.1080, -17.8760, -718.0046, -0.1993, -17.3928], &[-24.4952, -9.6760, -3.1582, -4.5193, -17.7497], &[0.0428, -0.0583, -0.3409, 0.0105, 0.1175]]),
];

#[test]
fn the_reader_gives_what_the_makers_own_runtime_gives() {
    let m = models();
    for ((name, want), net) in REFERENCE.iter().zip([&m.faces, &m.near, &m.points, &m.parts, &m.bodies, &m.joints]) {
        let n: usize = net.input().iter().product();
        let x: Vec<f32> = (0..n).map(|i| ((i as f64 * 0.37).sin() * 0.5 + 0.5 * (i as f64 * 0.0011).cos()) as f32).collect();
        let out = net.run(&x).unwrap();
        assert_eq!(out.len(), want.len(), "{name}");
        for (o, want) in out.iter().zip(*want) { for (k, w) in want.iter().enumerate() {
            let v = o[if want.len() > 1 { o.len() * k / 5 } else { 0 }];
            assert!((v - w).abs() < 0.002 + w.abs() * 0.0005, "{name}: {v} beside {w}");
        } }
    }
}
