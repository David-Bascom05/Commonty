//! The list's own files, for real: made-up faces are found, put straight and told apart.
mod common;
use common::{auraface, beside, dark, finder, leaning, light, points, sface, turned, Rgb};
use commonty_ai_faces::{like, models, Face, Faces, Finder, Picture, Points, Ready};
use std::path::PathBuf;

fn bytes(p: PathBuf) -> Vec<u8> {
    std::fs::read(p).unwrap()
}
fn ready(id: &str) -> Ready {
    let m = models::by_id(id).unwrap();
    let file = if id == "sface" { sface() } else { auraface() };
    Ready::open(&m.file.sha256, &bytes(finder()), &bytes(points()), bytes(file), Some((m.wants, m.likeness)), 4, Default::default()).unwrap()
}
fn look(r: &mut Ready, p: &Rgb) -> Vec<Face> {
    r.look(&Picture::new(p.w, p.h, &p.bytes).unwrap()).unwrap()
}

#[test]
fn a_face_is_found_in_every_tone_leaning_or_turned_and_is_the_same_face() {
    for id in ["sface", "auraface"] {
        let mut r = ready(id);
        let mut one = |p: Rgb| {
            let mut f = look(&mut r, &p);
            assert_eq!(f.len(), 1, "one face");
            f.remove(0)
        };
        let (a, b, c, d) = (one(light()), one(dark()), one(leaning()), one(turned()));
        for f in [&a, &b, &c, &d] {
            // the head is drawn around (0.5, 0.45)
            assert!(f.place.x < 0.4 && f.place.x + f.place.w > 0.6 && f.place.y < 0.35 && f.place.y + f.place.h > 0.55 && f.sure > 0.8, "{:?}", f.place);
            assert!((f.numbers.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 1e-3);
        }
        let surely = models::by_id(id).unwrap().likeness.surely;
        assert!(like(&a.numbers, &c.numbers).unwrap() > surely, "put straight: {id}");
        assert!(like(&a.numbers, &d.numbers).unwrap() > surely, "turned a little: {id}");
        assert!(d.clear < a.clear);
    }
}

#[test]
fn each_face_of_a_picture_has_its_own_place_and_a_picture_without_one_has_none() {
    let mut r = ready("sface");
    let f = look(&mut r, &beside(&[light(), dark(), leaning()]));
    assert_eq!(f.len(), 3);
    let mut at: Vec<f32> = f.iter().map(|f| f.place.x + f.place.w / 2.0).collect();
    at.sort_by(f32::total_cmp);
    assert!(at.iter().zip([1.0 / 6.0, 0.5, 5.0 / 6.0]).all(|(a, b)| (a - b).abs() < 0.05), "{at:?}");
    // the wall behind them, and pictures that are hardly any
    let p = light();
    let wall = Rgb { w: p.w, h: 40, bytes: p.bytes[..p.w * 40 * 3].to_vec() };
    assert!(look(&mut r, &wall).is_empty());
    for (w, h) in [(1, 1), (1, 900), (900, 1), (33, 31)] {
        assert!(look(&mut r, &Rgb { w, h, bytes: vec![200; w * h * 3] }).is_empty());
    }
    assert!(Picture::new(10, 10, &[0; 299]).is_err() && Picture::new(0, 0, &[]).is_err() && Picture::new(1 << 40, 1 << 40, &[]).is_err());
}

/// For who draws on a face (Portrait): with no model that compares
#[test]
fn a_finder_alone_gives_every_point_steady_enough_to_draw_on() {
    let mut r = Finder::open(&bytes(finder()), &bytes(points()), 4).unwrap();
    for (name, p) in [("light", light()), ("dark", dark()), ("leaning", leaning()), ("turned", turned())] {
        let mut look = |p: &Rgb| r.look(&Picture::new(p.w, p.h, &p.bytes).unwrap(), Points::Resting).unwrap().remove(0);
        let f = look(&p);
        assert_eq!(f.points.len(), 478);
        // the irises lie in a row with the nose under them, and each one's four edges round its middle
        let mid = |i: usize| f.points[i + 1..i + 5].iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 / 4.0, a.1 + p.1 / 4.0));
        let apart = (f.points[473].0 - f.points[468].0).hypot(f.points[473].1 - f.points[468].1);
        for i in [468, 473] {
            assert!((mid(i).0 - f.points[i].0).hypot(mid(i).1 - f.points[i].1) < 0.05 * apart, "{name}");
        }
        // the same picture moved by a few pixels: the same points, moved
        let (dx, dy) = (7, 5);
        let moved = Rgb { w: p.w - dx, h: p.h - dy, bytes: (dy..p.h).flat_map(|y| p.bytes[(y * p.w + dx) * 3..(y + 1) * p.w * 3].to_vec()).collect() };
        let g = look(&moved);
        let most = f.points.iter().zip(&g.points).map(|(a, b)| (a.0 - b.0 - dx as f32).hypot(a.1 - b.1 - dy as f32)).fold(0.0, f32::max);
        assert!(most < 0.06 * apart, "{name}: {most} of {apart}");
    }
    // a face cut by the picture's edge keeps its points beyond it
    let p = light();
    let w = p.w / 2;
    let half = Rgb { w, h: p.h, bytes: (0..p.h).flat_map(|y| p.bytes[y * p.w * 3..(y * p.w + w) * 3].to_vec()).collect() };
    let found = r.look(&Picture::new(half.w, half.h, &half.bytes).unwrap(), Points::Resting).unwrap();
    assert!(found.len() == 1 && found[0].points.iter().any(|p| p.0 > w as f32));
}

/// A person's own file: known by what it is, not by its name
#[test]
fn an_own_file_is_asked_how_it_wants_its_picture_and_what_its_numbers_mean() {
    let open = |own: &[u8]| Ready::open("mine", &bytes(finder()), &bytes(points()), own.to_vec(), None, 4, Default::default());
    for (id, file) in [("sface", sface()), ("auraface", auraface())] {
        let file = bytes(file);
        let (mut mine, mut theirs) = (open(&file).unwrap(), ready(id));
        assert_eq!(mine.likeness(), None, "it does not say");
        assert_eq!(look(&mut mine, &light())[0].numbers, look(&mut theirs, &light())[0].numbers, "{id}: its colours were guessed right");
        if id == "sface" {
            // the same with a maker's word in it
            let said: Vec<u8> = [("commonty.surely", "0.6"), ("commonty.maybe", "0.4")].iter().flat_map(|(k, v)| {
                let both = [&[0x0a, k.len() as u8], k.as_bytes(), &[0x12, v.len() as u8], v.as_bytes()].concat();
                [vec![0x72, both.len() as u8], both].concat()
            }).collect();
            let l = open(&[file, said].concat()).unwrap().likeness().unwrap();
            assert_eq!((l.surely, l.maybe), (0.6, 0.4));
        }
    }
    // a network of another use, and a file that is none
    assert!(open(&bytes(finder())).is_err());
    assert!(open(b"not a model").is_err());
}

#[test]
fn a_look_that_is_told_to_stop_ends_and_says_so() {
    let m = models::by_id("sface").unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut r = Ready::open("s", &bytes(finder()), &bytes(points()), bytes(sface()), Some((m.wants, m.likeness)), 4, stop.clone()).unwrap();
    let p = light();
    let p = Picture::new(p.w, p.h, &p.bytes).unwrap();
    assert_eq!(r.look(&p).unwrap().len(), 1);
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(r.look(&p).is_err());
}

#[test]
#[ignore = "prints what memory a model takes"]
fn memory() {
    let said = |what: &str| {
        let s = std::fs::read_to_string("/proc/self/status").unwrap();
        println!("{what}: {:?}", s.lines().filter(|l| l.starts_with("VmHWM") || l.starts_with("VmRSS")).collect::<Vec<_>>());
    };
    for (id, at) in [("sface", sface()), ("auraface", auraface())] {
        let m = models::by_id(id).unwrap();
        std::fs::write("/proc/self/clear_refs", "5").unwrap();
        said("before");
        let mut r = Ready::open(id, &bytes(finder()), &bytes(points()), bytes(at), Some((m.wants, m.likeness)), 4, Default::default()).unwrap();
        said(id);
        let p = light();
        r.look(&Picture::new(p.w, p.h, &p.bytes).unwrap()).unwrap();
        said("looked");
    }
}
