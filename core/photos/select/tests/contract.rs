//! What every tool that takes a selection may count on (photos.md, Selecting).
use commonty_photos_core::recipe::{Point, Rect};
use commonty_photos_select::*;

const P: fn(f32, f32) -> Point = |x, y| Point { x, y };

// a red ball with a yellow spot on it, and a small blue one, on grey with
// some grain; and the red ball's own mask
fn balls(w: u32, h: u32) -> (Picture, Mask) {
    let within = |x: u32, y: u32, cx: f32, cy: f32, r: f32| {
        let d = ((x as f32 + 0.5) / w as f32 - cx).hypot(((y as f32 + 0.5) / h as f32 - cy) * h as f32 / w as f32);
        d <= r
    };
    let (mut rgb, mut ball) = (Vec::new(), Vec::new());
    for y in 0..h { for x in 0..w {
        let grain = ((x * 7919 + y * 104_729) % 97) as f32 / 97.0 * 0.03;
        let red = within(x, y, 0.35, 0.5, 0.2);
        let c = if within(x, y, 0.35, 0.5, 0.06) { [0.8, 0.7, 0.05] } else if red { [0.6, 0.05, 0.05] } else if within(x, y, 0.8, 0.3, 0.07) { [0.05, 0.1, 0.7] } else { [0.35, 0.35, 0.35] };
        rgb.push(c.map(|v| v + grain));
        ball.push(if red { 255 } else { 0 });
    } }
    (Picture::new(w, h, rgb).unwrap(), Mask::new(w, h, ball).unwrap())
}

fn open(w: u32, h: u32) -> (Selecting, Box<dyn Reading>, Mask) {
    let (p, ball) = balls(w, h);
    let read = Plain.read(&p).unwrap();
    (Selecting::new("one", p).unwrap(), read, ball)
}

#[test]
fn a_tap_takes_the_thing_then_its_part_then_the_thing_again() {
    let (mut s, read, ball) = open(600, 400);
    let tap = || Ask::Point(P(0.35, 0.5));
    let n = s.ask(&*read, tap(), How::New).unwrap();
    let whole = s.mask().clone();
    assert!(whole.overlap(&ball).unwrap() > 0.93, "{}", whole.overlap(&ball).unwrap());
    assert!(n > 1, "the spot is a part of it");
    s.ask(&*read, tap(), How::New).unwrap();
    assert!((s.mask().part() / whole.part()) < 0.2, "the spot alone");
    for _ in 2..=n { s.ask(&*read, tap(), How::New).unwrap(); }
    assert_eq!(s.mask(), &whole);
}

#[test]
fn a_loose_circle_closes_on_the_thing_and_a_box_takes_each_in_it() {
    let (mut s, read, ball) = open(600, 400);
    let round = (0..40).map(|i| { let a = i as f32 / 40.0 * std::f32::consts::TAU; P(0.35 + 0.25 * a.cos(), 0.5 + 0.4 * a.sin()) }).collect();
    assert_eq!(s.ask(&*read, Ask::Circle(round), How::New).unwrap(), 1);
    assert!(s.mask().overlap(&ball).unwrap() > 0.9, "{}", s.mask().overlap(&ball).unwrap());
    s.ask(&*read, Ask::Box(Rect { x: 0.7, y: 0.1, w: 0.25, h: 0.4 }), How::Add).unwrap();
    assert!(s.mask().at(0.8, 0.3) > 0.9 && s.mask().at(0.35, 0.5) > 0.9 && s.mask().at(0.6, 0.9) < 0.1);
}

#[test]
fn hands_need_no_finding_and_every_step_can_be_undone() {
    struct Nothing;
    impl Reading for Nothing { fn find(&self, _: &Ask) -> Result<Vec<Found>, Why> { Ok(vec![]) } }
    let (p, _) = balls(300, 200);
    let mut s = Selecting::new("one", p).unwrap();
    assert_eq!(s.ask(&Nothing, Ask::Point(P(0.5, 0.5)), How::New).unwrap(), 0);
    assert!(!s.undo(), "finding nothing is no step");
    s.ask(&Nothing, Ask::Outline(vec![P(0.1, 0.1), P(0.9, 0.1), P(0.9, 0.9), P(0.1, 0.9)]), How::New).unwrap();
    assert!((s.mask().part() - 0.64).abs() < 0.02, "{}", s.mask().part());
    let square = s.mask().clone();
    s.ask(&Nothing, Ask::Brush { line: vec![P(0.0, 0.5), P(1.0, 0.5)], size: 0.1 }, How::Take).unwrap();
    assert!(s.mask().at(0.5, 0.5) < 0.01 && s.mask().at(0.5, 0.3) > 0.99);
    s.invert().unwrap();
    assert!(s.mask().at(0.5, 0.5) > 0.99 && s.mask().at(0.5, 0.3) < 0.01);
    s.grow(0.05).unwrap();
    assert!(s.mask().at(0.5, 0.64) > 0.99);
    s.soften(0.04).unwrap();
    assert!((0.05..0.95).contains(&s.mask().at(0.5, 0.65)), "{}", s.mask().at(0.5, 0.65));
    for _ in 0..4 { assert!(s.undo()); }
    assert_eq!(s.mask(), &square);
    assert!(s.undo() && s.mask().is_empty() && !s.undo());
}

#[test]
fn growing_and_shrinking_move_the_edge_by_what_was_asked() {
    let mut m = Mask::outline(200, 100, &[P(0.25, 0.25), P(0.75, 0.25), P(0.75, 0.75), P(0.25, 0.75)]).unwrap();
    assert_eq!(m.bounds(), Some((50, 25, 100, 50)));
    m.grow(0.05);
    assert_eq!(m.bounds(), Some((40, 15, 120, 70)));
    m.grow(-0.1);
    assert_eq!(m.bounds(), Some((60, 35, 80, 30)));
}

#[test]
fn a_thin_wire_gets_a_soft_edge_and_a_flat_place_no_haze() {
    // a bright wire half a pixel wide on dark, marked roughly and too wide
    let (w, h) = (200u32, 100u32);
    let rgb = (0..w * h).map(|i| if i % w == 100 { [0.5; 3] } else if i % w == 101 { [0.2; 3] } else { [0.02; 3] }).collect();
    let p = Picture::new(w, h, rgb).unwrap();
    let rough = Mask::stroke(w, h, &[P(0.5025, 0.0), P(0.5025, 1.0)], 0.02).unwrap();
    let m = soften_to(&rough, &p, 0.02).unwrap();
    let row = |x: usize| m.cover()[50 * w as usize + x];
    assert!(row(100) > 200, "{}", row(100));
    assert!(row(101) > 0 && row(101) < row(100), "{}", row(101));
    assert!((0..90).chain(112..200).all(|x| row(x) == 0));
    assert!(row(98) < 60 && row(103) < 60, "what is beside the wire is let go: {} {}", row(98), row(103));
}

// Threat: a selection made for one photo is used on another
#[test]
fn a_selection_is_refused_for_another_photo() {
    let (mut s, read, _) = open(300, 200);
    s.ask(&*read, Ask::Point(P(0.35, 0.5)), How::New).unwrap();
    let kept = s.done();
    assert_eq!(kept.mask("one").unwrap(), s.mask());
    assert_eq!(kept.mask("two"), Err(Why::OtherPhoto));
    let (p, _) = balls(300, 200);
    assert_eq!(Selecting::again(&kept, "two", p.clone()).err(), Some(Why::OtherPhoto));
    // on its own it goes on from there
    let mut again = Selecting::again(&kept, "one", p).unwrap();
    again.invert().unwrap();
    assert_eq!(again.done().steps().len(), 2);
}

// Threat: a selection from a program or a damaged file
#[test]
fn what_is_kept_reads_back_and_what_is_not_one_is_refused() {
    let (mut s, read, _) = open(600, 400);
    s.ask(&*read, Ask::Point(P(0.35, 0.5)), How::New).unwrap();
    let kept = s.done();
    kept.check().unwrap();
    let text = serde_json::to_string(&kept).unwrap();
    assert!(text.len() < 20_000, "{} bytes", text.len());
    assert_eq!(serde_json::from_str::<Selection>(&text).unwrap(), kept);
    let mut v = serde_json::to_value(&kept).unwrap();
    for (k, bad) in [("w", 601), ("w", 0), ("h", 4_000_000_000u32), ("h", 399), ("h", 401)] {
        let was = v["mask"][k].clone();
        v["mask"][k] = bad.into();
        assert!(serde_json::from_value::<Selection>(v.clone()).is_err(), "{k} {bad}");
        v["mask"][k] = was;
    }
    v["v"] = 2.into();
    assert!(serde_json::from_value::<Selection>(v).unwrap().check().is_err());
    let all = |x| Ask::Brush { line: vec![P(x, 0.5)], size: 0.1 };
    for bad in [Ask::Point(P(f32::NAN, 0.5)), Ask::Point(P(0.5, 1.5)), Ask::Circle(vec![P(0.1, 0.1); 2]), Ask::Outline(vec![P(0.1, 0.1); 20_001]), Ask::Box(Rect { x: 0.5, y: 0.5, w: 0.6, h: 0.1 }),
        Ask::Box(Rect { x: 0.5, y: 0.5, w: f32::NAN, h: 0.1 }), Ask::Words(" ".into()), Ask::Words("a".repeat(201)), all(-0.1), Ask::Brush { line: vec![], size: 0.1 }, Ask::Brush { line: vec![P(0.5, 0.5)], size: f32::INFINITY }] {
        assert!(matches!(s.ask(&*read, bad, How::New), Err(Why::Bad(_))));
    }
    for by in [f32::NAN, 2.0] { assert!(s.grow(by).is_err() && s.soften(by).is_err()); }
    assert_eq!(s.done(), kept, "nothing refused was a step");
}

#[test]
fn what_needs_a_model_says_so() {
    let (mut s, read, _) = open(300, 200);
    for ask in [Ask::Ready(Ready::Subject), Ask::Ready(Ready::People), Ask::Words("the red ball".into())] {
        assert_eq!(s.ask(&*read, ask, How::New), Err(Why::NeedsModel));
    }
    assert!(s.mask().is_empty());
}

#[test]
fn pictures_of_one_pixel_or_one_colour_do_no_harm() {
    for (w, h) in [(1, 1), (1, 500), (700, 1), (64, 64)] {
        let p = Picture::from_srgb(w, h, &vec![90; (w * h * 3) as usize]).unwrap();
        let read = Plain.read(&p).unwrap();
        let mut s = Selecting::new("one", p).unwrap();
        for ask in [Ask::Point(P(1.0, 1.0)), Ask::Box(Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }), Ask::Circle(vec![P(0.0, 0.0), P(1.0, 0.0), P(1.0, 1.0)])] { s.ask(&*read, ask, How::Add).unwrap(); }
        s.grow(0.5).unwrap();
        s.soften(1.0).unwrap();
    }
}

// Photos.md: a tap answers within 100 ms once the photo has been read. The
// bound here is a wide one, so a busy computer does not fail it.
#[test]
fn a_tap_is_quick_once_the_photo_is_read() {
    let (p, _) = balls(1600, 1067);
    let t = std::time::Instant::now();
    let read = Plain.read(&p).unwrap();
    let reading = t.elapsed();
    let mut s = Selecting::new("one", p).unwrap();
    let t = std::time::Instant::now();
    s.ask(&*read, Ask::Point(P(0.35, 0.5)), How::New).unwrap();
    println!("read {reading:?}, tap {:?}", t.elapsed());
    assert!(t.elapsed().as_secs() < 5);
}

// a finder that knows a thing is one tap wider than it first said
struct Mends;
impl commonty_photos_select::Reading for Mends {
    fn find(&self, _: &Ask) -> Result<Vec<commonty_photos_select::Found>, Why> {
        let mask = Mask::outline(100, 100, &square(0.1, 0.5))?;
        Ok(vec![commonty_photos_select::Found { name: String::new(), sure: 1.0, mask }])
    }
    fn mend(&self, _: &Mask, places: &[(Point, bool)]) -> Result<Option<Mask>, Why> {
        // right of the middle it answers with another thing altogether
        let (from, to) = match places { [_, (p, true)] if p.x < 0.7 => (0.1, 0.7), [.., (_, false)] => (0.1, 0.4), _ => (0.8, 0.9) };
        Mask::outline(100, 100, &square(from, to)).map(Some)
    }
}
fn square(a: f32, b: f32) -> Vec<Point> { [(a, a), (b, a), (b, b), (a, b)].map(|(x, y)| Point { x, y }).to_vec() }

#[test]
fn a_further_tap_puts_the_thing_right_and_never_changes_it_for_another() {
    let wide = |s: &Selecting| (s.mask().part().sqrt() * 10.0).round();
    let start = || { let mut s = Selecting::new("one", Picture::new(100, 100, vec![[0.5; 3]; 10_000]).unwrap()).unwrap(); s.ask(&Mends, Ask::Point(Point { x: 0.3, y: 0.3 }), How::New).unwrap(); s };
    let mut s = start();
    assert_eq!(wide(&s), 4.0);
    s.ask(&Mends, Ask::Point(Point { x: 0.6, y: 0.6 }), How::Add).unwrap();
    assert_eq!(wide(&s), 6.0);
    s.ask(&Mends, Ask::Point(Point { x: 0.5, y: 0.5 }), How::Take).unwrap();
    assert_eq!(wide(&s), 3.0);
    // the finder left the thing for another: what is at the tap is added to it instead
    let mut s = start();
    s.ask(&Mends, Ask::Point(Point { x: 0.85, y: 0.85 }), How::Add).unwrap();
    assert_eq!(wide(&s), 4.0);
}

// two things found by words: each goes at a tap, whole, and comes back at one
#[test]
fn what_words_found_is_tapped_off_one_by_one() {
    struct Two;
    impl Reading for Two {
        fn find(&self, ask: &Ask) -> Result<Vec<Found>, Why> {
            let one = |x: u32| Found { name: "ball".into(), sure: 0.9, mask: Mask::new(60, 40, (0..2400).map(|i| if (x..x + 10).contains(&(i % 60)) && (10..20).contains(&(i / 60)) { 255 } else { 0 }).collect()).unwrap() };
            Ok(match ask { Ask::Words(_) => vec![one(10), one(40)], _ => vec![] })
        }
    }
    let mut s = Selecting::new("a", Picture::new(60, 40, vec![[0.5; 3]; 2400]).unwrap()).unwrap();
    assert_eq!(s.ask(&Two, Ask::Words("balls".into()), How::New), Ok(2));
    let both = s.mask().clone();
    let at = |x: f32| Ask::Point(P(x, 0.37));
    assert_eq!(s.ask(&Two, at(0.25), How::Take), Ok(1));
    assert!(s.mask().at(0.25, 0.37) < 0.1 && s.mask().at(0.75, 0.37) > 0.9);
    // where nothing is selected there is nothing to take
    assert_eq!(s.ask(&Two, at(0.25), How::Take), Ok(0));
    assert_eq!(s.ask(&Two, at(0.25), How::Add), Ok(1));
    assert_eq!(*s.mask(), both);
    assert!(s.undo() && s.mask().at(0.25, 0.37) < 0.1);
}

// thick and thin letters, light on dark and dark on light, on a ground that grows lighter along the line
#[test]
fn of_a_line_of_text_its_letters_are_taken_and_not_their_ground() {
    let (w, h) = (400u32, 120u32);
    for (thick, ink) in [(3, 0.02f32), (9, 0.02), (4, 0.9), (9, 0.9)] {
        // rows of upright and level strokes, 40 high
        let stroke = |x: u32, y: u32| (40..360).contains(&x) && (40..80).contains(&y) && ((x - 40) % 32 < thick || (y < 40 + thick && (x - 40) % 32 < 22));
        let rgb = (0..w * h).map(|i| {
            let (x, y) = (i % w, i / w);
            let grain = ((x * 7919 + y * 104_729) % 97) as f32 / 97.0 * 0.02;
            if stroke(x, y) { [ink; 3] } else { [0.15 + 0.2 * x as f32 / w as f32 + grain, 0.2 + grain, 0.3] }
        }).collect();
        let p = Picture::new(w, h, rgb).unwrap();
        let line = [P(0.09, 0.3), P(0.91, 0.3), P(0.91, 0.7), P(0.09, 0.7)];
        let m = letters(&p, &line).unwrap();
        let (mut got, mut all, mut more, mut rest) = (0, 0, 0, 0);
        for i in 0..w * h {
            let (x, y, on) = (i % w, i / w, m.cover()[i as usize] >= 128);
            if stroke(x, y) { all += 1; got += u32::from(on); }
            // what is not within the soft rim of a letter
            else if !(0..81).any(|k| stroke((x + k % 9).saturating_sub(4), (y + k / 9).saturating_sub(4))) { rest += 1; more += u32::from(on); }
        }
        assert!(got as f32 > 0.97 * all as f32, "{thick} {ink}: {got} of {all} letter");
        assert!((more as f32) < 0.02 * rest as f32, "{thick} {ink}: {more} of {rest} ground");
    }
    let plain = Picture::new(50, 50, vec![[0.4; 3]; 2500]).unwrap();
    assert!(letters(&plain, &[P(0.1, 0.1), P(0.9, 0.1), P(0.9, 0.4), P(0.1, 0.4)]).unwrap().is_empty(), "nothing is written there");
    assert!(letters(&plain, &[P(f32::NAN, 0.1), P(0.9, 0.1), P(0.9, 0.4), P(0.1, 0.4)]).is_err());
}

// a dark ball with strands of hair standing off it, on a wall light and dark in turn; how much of each pixel it covers
fn hairy() -> (Picture, Vec<f32>) {
    const N: u32 = 300;
    let cover: Vec<f32> = (0..N * N).map(|i| {
        // each pixel looked at in 16 places
        (0..16).filter(|k| {
            let (x, y) = ((i % N) as f32 + (k % 4) as f32 / 4.0 + 0.125 - 150.0, (i / N) as f32 + (k / 4) as f32 / 4.0 + 0.125 - 150.0);
            let (r, a) = (x.hypot(y), y.atan2(x) / std::f32::consts::TAU * 60.0);
            r < 70.0 || (r < 92.0 && (a - a.round()).abs() * r * std::f32::consts::TAU / 60.0 < 0.8)
        }).count() as f32 / 16.0
    }).collect();
    let rgb = cover.iter().enumerate().map(|(i, c)| { let b = 0.5 + 0.2 * ((i as u32 / N) as f32 / 30.0).sin(); [0.05, 0.03, 0.02].map(|f| f * c + b * (1.0 - c)) }).collect();
    (Picture::new(N, N, rgb).unwrap(), cover)
}

#[test]
fn an_edge_found_roughly_is_settled_to_the_strand() {
    let (p, truth) = hairy();
    // as a model says it: a ball as large as the hair reaches, in doubt towards its edge
    let rough = Mask::new(300, 300, (0..90_000).map(|i| (((92.0 - ((i % 300) as f32 - 149.5).hypot((i / 300) as f32 - 149.5)) / 22.0).clamp(0.0, 1.0) * 255.0) as u8).collect()).unwrap();
    let off = |m: &Mask| {
        let near: Vec<usize> = (0..90_000).filter(|&i| (72.0..95.0).contains(&((i % 300) as f32 - 149.5).hypot((i / 300) as f32 - 149.5))).collect();
        near.iter().map(|&i| (f32::from(m.cover()[i]) / 255.0 - truth[i]).abs()).sum::<f32>() / near.len() as f32
    };
    let out = commonty_photos_select::soften_to(&rough, &p, 0.006).unwrap();
    assert!(off(&rough) > 0.3 && off(&out) < 0.08, "{} became {}", off(&rough), off(&out));
    // the middle and what is far off are as they were
    assert!(out.at(0.5, 0.5) == 1.0 && out.at(0.05, 0.05) == 0.0);
}

// a wire across a picture light on one side and dark on the other, hidden for a little way
fn strung(x: f32, y: f32) -> bool { (y - 100.0 - 0.15 * x - 0.0002 * (x - 400.0).powi(2)).abs() <= 1.3 }
fn street() -> Picture {
    Picture::new(800, 500, (0..400_000).map(|i| {
        let (x, y) = ((i % 800) as f32, (i / 800) as f32);
        if strung(x, y) && !(500.0..515.0).contains(&x) { [0.02; 3] } else if (x - 200.0).hypot(y - 350.0) < 80.0 { [0.5, 0.1, 0.1] } else if x < 300.0 { [0.3, 0.45, 0.7] } else { [0.12, 0.3, 0.15 + 0.05 * (x * 0.05).sin()] }
    }).collect()).unwrap()
}

// a finder that says of every tap: this hill, so sure of it
struct Hill(f32);
impl Reading for Hill {
    fn find(&self, _: &Ask) -> Result<Vec<Found>, Why> { Ok(vec![Found { name: String::new(), sure: self.0, mask: Mask::new(800, 500, (0..400_000).map(|i| if i / 800 > 100 { 255 } else { 0 }).collect())? }]) }
}

#[test]
fn a_tap_on_a_wire_selects_it_before_what_is_only_guessed_to_be_there() {
    let p = street();
    let on = P(0.5, (100.0 + 60.0) / 500.0);
    let all: Vec<usize> = (0..400_000).filter(|&i| strung((i % 800) as f32, (i / 800) as f32)).collect();
    for (sure, first) in [(0.6, 0), (0.95, 1)] {
        let mut s = Selecting::new("one", p.clone()).unwrap();
        for tap in 0..2 {
            assert_eq!(s.ask(&Hill(sure), Ask::Point(on), How::New).unwrap(), 2);
            if tap == first {
                let held = all.iter().filter(|&&i| s.mask().cover()[i] > 127).count() as f32 / all.len() as f32;
                assert!(held > 0.95, "past the gap, from end to end: {held}");
                assert!(s.mask().part() < 0.015, "and little beside it: {}", s.mask().part());
            } else { assert!(s.mask().part() > 0.5, "{}", s.mask().part()); }
        }
    }
    // a thing, its edge, a wall, and a place that is none
    for at in [P(0.25, 0.7), P(0.35, 0.7), P(0.9, 0.9)] { assert!(wire(&p, at).unwrap().is_none(), "{at:?}"); }
    for bad in [P(1.5, 0.5), P(0.5, f32::NAN)] { assert!(wire(&p, bad).is_err()); }
}
