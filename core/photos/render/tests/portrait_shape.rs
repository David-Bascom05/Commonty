//! Portrait's shape on made-up people alone: what bends, and above all what
//! does not. What is truly behind a person is known, as the same wall can be
//! drawn with nobody before it.
use commonty_photos_core::{found::{At, Found}, recipe::Recipe, tools::Tool};
use commonty_photos_render::{Photo, RgbImage};
use commonty_photos_testing::madeup::{make, Look, BROWS, EYES};
use serde_json::{json, Value};

struct Drawn { img: RgbImage, found: Found }
fn drawn(l: &Look) -> Drawn { let m = make(l); Drawn { img: RgbImage::from_raw(m.width as u32, m.height as u32, m.rgb).unwrap(), found: m.found } }
fn with(d: &Drawn, set: &Value) -> RgbImage {
    let mut one = set.clone();
    one["person"] = json!(1);
    one["found"] = serde_json::to_value(&d.found.people[0]).unwrap();
    let mut r = Recipe::default();
    r.set("portrait", Some(Tool::new(1, json!({ "people": [one] }))));
    r.check().unwrap();
    Photo::of(&d.img, d.img.dimensions()).draw(&r).unwrap()
}
fn look(tone: usize) -> Look { Look { tone, width: 540, height: 660, scale: 18.0, ..Look::default() } }
fn near(a: [u8; 3], b: [u8; 3], by: u8) -> bool { (0..3).all(|c| a[c].abs_diff(b[c]) <= by) }

// all of somebody, standing
fn standing(tone: usize) -> Look { Look { tone, width: 620, height: 900, scale: 4.5, at: At { x: 0.5, y: 0.17 }, body: true, ..Look::default() } }

// what of the picture was the person's and is the wall's now, and how much of
// it is not as the wall truly is
fn behind(on_lines: Look, set: &Value) -> (usize, usize, RgbImage) {
    let plain = Look { lined: false, ..on_lines.clone() };
    let nobody = |l: &Look| drawn(&Look { at: At { x: 9.0, y: 9.0 }, ..l.clone() }).img;
    let (a, b) = (drawn(&on_lines), drawn(&plain));
    let (after, flat) = (with(&a, set), with(&b, set));
    let (wall, bare) = (nobody(&on_lines), nobody(&plain));
    let (mut all, mut wrong) = (0, 0);
    for (x, y, p) in after.enumerate_pixels() {
        // on the plain wall it is plain to see who is where
        if near(flat.get_pixel(x, y).0, bare.get_pixel(x, y).0, 5) && !near(b.img.get_pixel(x, y).0, bare.get_pixel(x, y).0, 5) { all += 1; wrong += usize::from(!near(p.0, wall.get_pixel(x, y).0, 24)); }
    }
    (all, wrong, after)
}

// one line for each tool: how much of what came free is not as the wall is, in
// tones 1, 4, 7 and 10
#[test]
fn lines_behind_go_on_where_the_person_was() {
    for (name, set, most) in [("width", json!({ "width": -100 }), 7), ("v", json!({ "v": 100 }), 17), ("head", json!({ "head": -100 }), 3), ("short", json!({ "short": 100 }), 13), ("lean", json!({ "lean": 100 }), 4)] {
        let all: Vec<(usize, usize)> = [1, 4, 7, 10].iter().map(|&t| { let (a, w, _) = behind(look(t), &json!({ "face": set })); (a, w) }).collect();
        println!("{name:<8} {}", all.iter().map(|(a, w)| format!("{a:5} {:4.1}%", *w as f32 * 100.0 / (*a).max(1) as f32)).collect::<Vec<_>>().join("  "));
        assert!(all.iter().all(|(a, w)| *a > 1000 && w * 100 < a * most), "{name}");
    }
}

#[test]
fn lines_behind_go_on_beside_a_body() {
    for (name, set, most) in [("waist", json!({ "waist": -100 }), 3), ("arms", json!({ "arms": -100 }), 7), ("legs thinner", json!({ "thighs": -100, "calves": -100 }), 7), ("long legs", json!({ "legs": 100 }), 4)] {
        let all: Vec<(usize, usize)> = [1, 4, 7, 10].iter().map(|&t| { let (a, w, _) = behind(standing(t), &json!({ "body": set })); (a, w) }).collect();
        println!("{name:<12} {}", all.iter().map(|(a, w)| format!("{a:5} {:4.1}%", *w as f32 * 100.0 / (*a).max(1) as f32)).collect::<Vec<_>>().join("  "));
        assert!(all.iter().all(|(a, w)| *a > 300 && w * 100 < a * most), "{name}");
    }
}

// how wide they are at a height, in centimetres from the head's middle: of the
// run of theirs that `x` is in
fn width(img: &RgbImage, wall: &RgbImage, x: f32, y: f32) -> usize {
    let (x, y) = ((310.0 + x * 4.5) as u32, (153.0 + y * 4.5) as u32);
    // (light skin has the wall's own colour here and there: three pixels of it end nothing)
    let on = |x: u32| (x.saturating_sub(1)..(x + 2).min(620)).any(|x| !near(img.get_pixel(x, y).0, wall.get_pixel(x, y).0, 8));
    (x..620).take_while(|&x| on(x)).count() + (0..x).rev().take_while(|&x| on(x)).count()
}
// where it is, what it does, and what it leaves
#[test]
fn a_body_goes_the_way_it_is_asked() {
    for tone in [2, 9] {
        let plain = Look { lined: false, ..standing(tone) };
        let (d, wall) = (drawn(&plain), drawn(&Look { at: At { x: 9.0, y: 9.0 }, ..plain.clone() }).img);
        let after = |set: Value| with(&d, &json!({ "body": set }));
        let at = |img: &RgbImage, x: f32, y: f32| width(img, &wall, x, y) as f32;
        for (name, x, y, rest) in [("waist", 0.0, 55.0, (9.5, 130.0)), ("forearms", 26.5, 62.0, (0.0, 55.0)), ("calves", 9.8, 135.0, (0.0, 55.0)), ("thighs", 9.0, 100.0, (26.5, 62.0))] {
            let (less, more) = (after(json!({ name: -100 })), after(json!({ name: 100 })));
            let (was, l, m) = (at(&d.img, x, y), at(&less, x, y), at(&more, x, y));
            assert!(l < was * 0.93 && m > was * 1.06, "{name} on {tone}: {l} {was} {m}");
            for img in [&less, &more] { assert!((at(img, rest.0, rest.1) - at(&d.img, rest.0, rest.1)).abs() <= 1.0, "{name} on {tone} moved another part"); }
        }
        // taller: the head higher and as large as it was, the feet where they stand
        let top = |img: &RgbImage| (0..900).find(|&y| !near(img.get_pixel(310, y).0, wall.get_pixel(310, y).0, 12)).unwrap();
        let tall = after(json!({ "height": 100 }));
        assert!(top(&tall) + 20 < top(&d.img), "{} {}", top(&tall), top(&d.img));
        assert_eq!(at(&tall, 9.8, 158.0), at(&d.img, 9.8, 158.0));
    }
}
#[test]
fn crooked_legs_come_straight() {
    let plain = Look { lined: false, knees: 12.0, ..standing(3) };
    let (d, wall) = (drawn(&plain), drawn(&Look { at: At { x: 9.0, y: 9.0 }, ..plain.clone() }).img);
    let after = with(&d, &json!({ "body": { "straight": 100 } }));
    // the gap between the knees
    let gap = |img: &RgbImage| (250..370).filter(|&x| near(img.get_pixel(x, 153 + 517).0, wall.get_pixel(x, 153 + 517).0, 12)).filter(|x| (270..350).contains(x)).count();
    assert!(gap(&after) * 10 < gap(&d.img) * 8, "{} {}", gap(&after), gap(&d.img));
}
// it never grows out of the photo
#[test]
fn a_head_stays_in_the_photo() {
    let l = Look { at: At { x: 0.5, y: 0.08 }, lined: false, ..standing(4) };
    let after = with(&drawn(&l), &json!({ "body": { "height": 100, "legs": 100, "neck": 100 } }));
    let wall = drawn(&Look { at: At { x: 9.0, y: 9.0 }, ..l.clone() }).img;
    assert!((0..620).all(|x| near(after.get_pixel(x, 0).0, wall.get_pixel(x, 0).0, 8)));
}
#[test]
fn what_is_pushed_goes_along_and_the_wall_does_not() {
    let d = drawn(&standing(5));
    let wall = drawn(&Look { at: At { x: 9.0, y: 9.0 }, ..standing(5) }).img;
    // the waist's right side, towards its middle
    let after = with(&d, &json!({ "push": [{ "r": 0.08, "at": [[0.60, 0.445], [0.56, 0.445]] }] }));
    let (was, is) = (width(&d.img, &wall, 0.0, 55.0), width(&after, &wall, 0.0, 55.0));
    assert!(is + 8 < was, "{is} {was}");
    // along the wall alone nothing happens
    assert_eq!(with(&d, &json!({ "push": [{ "r": 0.05, "at": [[0.08, 0.3], [0.14, 0.3]] }] })), d.img);
}
// light and shade on bare arms stronger, cloth and wall as they were
#[test]
fn muscle_is_on_skin_alone() {
    for tone in [1, 5, 10] {
        let d = drawn(&standing(tone));
        let after = with(&d, &json!({ "body": { "muscle": 100 } }));
        let changed = |x: std::ops::Range<u32>, y: std::ops::Range<u32>| y.flat_map(|y| x.clone().map(move |x| (x, y))).filter(|&(x, y)| !near(after.get_pixel(x, y).0, d.img.get_pixel(x, y).0, 1)).count();
        // the right forearm; the shirt; the wall
        let all = (changed(415..445, 385..480), changed(280..340, 260..440), changed(0..150, 0..900));
        assert!(all.0 > 100 && all.1 == 0 && all.2 == 0, "tone {tone}: {all:?}");
    }
}

// the wall beside them: a bent door frame is what gives a reshaped photo away
#[test]
fn the_wall_beside_them_is_the_same_to_the_bit() {
    for tone in [2, 6, 10] {
        let d = drawn(&look(tone));
        let wall = drawn(&Look { at: At { x: 9.0, y: 9.0 }, ..look(tone) }).img;
        for set in [json!({ "face": { "width": -100, "head": -100 } }), json!({ "face": { "width": 100, "head": 100 }, "hair": { "volume": 100 } })] {
            let after = with(&d, &set);
            let (w, h) = d.img.dimensions();
            let theirs: Vec<bool> = [&d.img, &after].iter().fold(vec![false; (w * h) as usize], |mut v, img| { for (i, (p, q)) in img.pixels().zip(wall.pixels()).enumerate() { v[i] |= !near(p.0, q.0, 2); } v });
            // (within a few pixels of them their edge is soft)
            let (mut beside, mut other) = (0, 0);
            for y in 0..h as i32 { for x in 0..w as i32 {
                let by = |r: i32| (-r..=r).step_by(3).any(|b| (-r..=r).step_by(3).any(|a| (0..w as i32).contains(&(x + a)) && (0..h as i32).contains(&(y + b)) && theirs[((y + b) * w as i32 + x + a) as usize]));
                if by(9) || !by(60) { continue; }
                beside += 1;
                other += usize::from(d.img.get_pixel(x as u32, y as u32) != after.get_pixel(x as u32, y as u32));
            } }
            assert!(beside > 10_000 && other == 0, "tone {tone}: {other} of {beside}");
        }
    }
}

// where each tool is to do something, and that it does on every tone; at 0 the
// photo is as it was
#[test]
fn each_tool_bends_and_goes_back() {
    let table: Vec<(&str, &str, f32)> = commonty_photos_core::portrait::SLIDERS.iter().filter(|s| matches!(s.group, "face" | "nose" | "mouth") || (s.group == "eyes" && ["size", "tall", "wide", "apart", "up", "tilt", "corner", "lower", "lid", "pupil", "puff"].contains(&s.name)) || (s.group == "brows" && s.name != "fill") || (s.group == "hair" && ["volume", "crown", "line", "frame"].contains(&s.name))).filter(|s| s.name != "even").map(|s| (s.group, s.name, s.low)).collect();
    assert!(table.len() >= 52, "{}", table.len());
    for tone in [1, 6, 10] {
        let d = drawn(&Look { lean: 6.0, turn: 8.0, ..look(tone) });
        for (group, name, low) in &table {
            for at in [100.0f32, *low] {
                let after = with(&d, &json!({ *group: { *name: at } }));
                let moved = d.img.pixels().zip(after.pixels()).filter(|(a, b)| !near(a.0, b.0, if tone > 8 { 1 } else { 3 })).count();
                if at == 0.0 { assert_eq!(moved, 0, "{group}.{name} at 0"); } else { assert!(moved > 25, "{group}.{name} {at} on tone {tone}: {moved}"); }
            }
        }
    }
}

// a face whose left eye and brow stand higher: they meet halfway, as if both were raised by half
#[test]
fn both_sides_alike() {
    for tone in [1, 5, 10] {
        let d = drawn(&look(tone));
        let mut uneven = Drawn { img: with(&d, &json!({ "eyes": { "up": { "left": 100 } }, "brows": { "up": { "left": 100 } } })), found: d.found.clone() };
        let f = uneven.found.people[0].face.as_mut().unwrap();
        // (a face's width apart: what was asked for, in the photo's height)
        let eyes = (f.at[263].x - f.at[33].x + f.at[362].x - f.at[133].x) / 2.0 * 540.0;
        for i in EYES[0].into_iter().chain([468, 469, 470, 471, 472]) { f.at[i].y -= 0.07 * eyes / 660.0; }
        for i in BROWS[0] { f.at[i].y -= 0.09 * eyes / 660.0; }
        let half = with(&d, &json!({ "eyes": { "up": 50 }, "brows": { "up": 50 } }));
        let after = with(&uneven, &json!({ "face": { "even": 100 } }));
        let apart = |img: &RgbImage| (200..310).flat_map(|y| (150..390).map(move |x| (x, y))).map(|(x, y)| { let (a, b) = (img.get_pixel(x, y).0, half.get_pixel(x, y).0); (0..3).map(|c| u64::from(a[c].abs_diff(b[c]))).sum::<u64>() }).sum::<u64>();
        let (was, is) = (apart(&uneven.img), apart(&after));
        println!("even {tone}: {:.0}% is left", is as f32 * 100.0 / was as f32);
        assert!(is * 10 < was * 8, "{was} {is}");
    }
}

#[test]
fn one_side_bends_alone() {
    let d = drawn(&look(4));
    let after = with(&d, &json!({ "eyes": { "size": { "left": 100 } }, "brows": { "up": { "left": 100 } } }));
    let (mut left, mut right) = (0, 0);
    for (x, y, p) in d.img.enumerate_pixels() { if p != after.get_pixel(x, y) { if x < 270 { left += 1 } else { right += 1 } } }
    assert!(left > 1000 && right == 0, "{left} {right}");
}

// a pulled thing never comes twice, however much is set at once
#[test]
fn nothing_folds_over() {
    let d = drawn(&look(3));
    let after = with(&d, &json!({ "eyes": { "size": 100, "tall": 100, "wide": 100, "apart": -100, "pupil": 100, "tilt": 100 }, "nose": { "size": -100, "wings": -100, "bridge": -100, "root": -100 }, "face": { "width": -100, "jaw": -100, "v": 100, "short": 100, "turn": 100 } }));
    // two whites with one iris each: along the eyes the light goes up and down no oftener than before
    let turns = |img: &RgbImage| (230..330u32).map(|y| { let l: Vec<bool> = (150..390u32).map(|x| img.get_pixel(x, y).0[2] > 165).collect(); l.windows(2).filter(|w| w[0] != w[1]).count() }).max().unwrap_or(0);
    assert!(turns(&after) <= turns(&d.img) + 2, "{} {}", turns(&after), turns(&d.img));
}

#[test]
fn a_held_place_stays() {
    let d = drawn(&look(5));
    let mut one = json!({ "person": 1, "face": { "width": -100 }, "mouth": { "full": 100 } });
    one["found"] = serde_json::to_value(&d.found.people[0]).unwrap();
    let mut r = Recipe::default();
    // the mouth and what is round it
    r.set("portrait", Some(Tool::new(1, json!({ "people": [one], "hold": [{ "r": 0.16, "at": [[0.5, 0.58]] }] }))));
    let after = Photo::of(&d.img, d.img.dimensions()).draw(&r).unwrap();
    let (mut held, mut all) = (0, 0);
    for (x, y, p) in d.img.enumerate_pixels() { if p != after.get_pixel(x, y) { all += 1; held += usize::from((x as f32 - 270.0).hypot(y as f32 - 382.8) < 50.0); } }
    assert!(held == 0 && all > 5000, "{held} {all}");
}

// two beside each other: the one who is not set is not touched, and is not
// what the wall is filled with
#[test]
fn the_other_person_stays() {
    let (a, b) = (drawn(&Look { at: At { x: 0.5, y: 0.45 }, ..look(3) }), drawn(&look(8)));
    let (w, h) = a.img.dimensions();
    let mut both = RgbImage::new(w * 2, h);
    for (x, y, p) in a.img.enumerate_pixels() { both.put_pixel(x, y, *p); both.put_pixel(x + w, y, *b.img.get_pixel(x, y)); }
    // what was found of the first, in the wider picture
    let mut found = a.found.people[0].clone();
    for area in found.face.iter_mut().map(|f| &mut f.round).chain(found.body.iter_mut().map(|b| &mut b.round)) { area.mid.x /= 2.0; area.half /= 2.0; }
    if let Some(f) = &mut found.face { for p in &mut f.at { p.x /= 2.0; } }
    if let Some(b) = &mut found.body { for p in &mut b.at { p.x /= 2.0; } }
    let d = Drawn { img: both, found: Found { people: vec![found], ..a.found } };
    let after = with(&d, &json!({ "face": { "width": -100, "head": -100 } }));
    let wrong = (0..h).flat_map(|y| (w..2 * w).map(move |x| (x, y))).filter(|&(x, y)| d.img.get_pixel(x, y) != after.get_pixel(x, y)).count();
    assert_eq!(wrong, 0);
}

// each place of the face moved by its name: what was there is where it was
// moved to, on a leaning head as well, and what is out of its reach stays
#[test]
fn a_place_moved_by_hand_is_where_it_was_moved_to() {
    for tone in [2, 9] {
        let d = drawn(&Look { lean: 12.0, ..look(tone) });
        let f = d.found.people[0].face.as_ref().unwrap();
        let (w, h) = (d.img.width() as f32, d.img.height() as f32);
        let p = |i: usize| (f.at[i].x * w, f.at[i].y * h);
        let mid = |a: usize, b: usize| { let (a, b) = (p(a), p(b)); ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0) };
        let (l, r) = (mid(33, 133), mid(263, 362));
        let e = (r.0 - l.0).hypot(r.1 - l.1);
        let (ax, ay) = ((r.0 - l.0) / e, (r.1 - l.1) / e);
        // how unlike a patch round a place is to the one round another
        let unlike = |a: &RgbImage, p: (f32, f32), b: &RgbImage, q: (f32, f32)| { let n = (0.05 * e) as i32; let mut s = 0; for y in -n..=n { for x in -n..=n { let at = |i: &RgbImage, p: (f32, f32)| i.get_pixel((p.0.round() as i32 + x) as u32, (p.1.round() as i32 + y) as u32).0; let (u, v) = (at(a, p), at(b, q)); s += (0..3).map(|c| i32::from(u[c].abs_diff(v[c]))).sum::<i32>(); } } s as f32 / (3 * (2 * n + 1) * (2 * n + 1)) as f32 };
        let mut worst = 0f32;
        for (name, i, by) in [("eye.out.left", 33, [-0.08, -0.05]), ("eye.in.right", 362, [-0.05, 0.05]), ("brow.peak.left", 105, [0.0, -0.1]), ("brow.out.right", 300, [0.06, -0.08]), ("nose.wing.left", 129, [0.06, 0.0]), ("mouth.corner.right", 291, [0.06, -0.09]), ("lip.under", 17, [0.0, 0.1])] {
            let now = with(&d, &json!({ "points": { name: by } }));
            let (at, d2) = (p(i), ((by[0] * ax - by[1] * ay) * e, (by[0] * ay + by[1] * ax) * e));
            let (there, stays) = (unlike(&d.img, at, &now, (at.0 + d2.0, at.1 + d2.1)), unlike(&d.img, at, &now, at));
            worst = worst.max(there / stays);
            assert!(there < stays * 0.6, "{name}, tone {tone}: {there} there, {stays} where it was");
            let far = d.img.enumerate_pixels().filter(|(x, y, _)| (*x as f32 - at.0).hypot(*y as f32 - at.1) > 0.45 * e).all(|(x, y, v)| v == now.get_pixel(x, y));
            assert!(far, "{name}, tone {tone}: what is out of its reach stays");
        }
        println!("tone {tone}: at most {:.0}% of the difference is left", worst * 100.0);
        // the edge of the face goes too, and the wall stays straight
        let (jaw, wall) = (with(&d, &json!({ "points": { "jaw.left": [-0.2, 0.0], "chin": [0.0, 0.2], "temple.right": [0.1, 0.0] } })), &d.img);
        assert!(jaw != *wall && (0..40).all(|x| (0..d.img.height()).all(|y| jaw.get_pixel(x, y) == wall.get_pixel(x, y))));
    }
}
