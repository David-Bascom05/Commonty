//! Collages made of photos of every shape: how they are arranged, what is
//! never cut, what stays, and how a page is drawn.
use commonty_fonts::Shelf;
use commonty_photos_collage::*;
use commonty_photos_core::recipe::Rect;
use commonty_photos_pieces::Kept;
use image::{Rgb, RgbImage};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

struct Dice(u64);
impl Dice {
    fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 }
    fn unit(&mut self) -> f32 { (self.next() >> 20 & 0xFFFF) as f32 / 65535.0 }
}

const SHAPES: [(u32, u32); 7] = [(4000, 3000), (3000, 4000), (4032, 2268), (2268, 4032), (3000, 3000), (6000, 4000), (9000, 3000)];

/// Made-up photos of mixed shapes, some with faces.
fn photos(n: usize, seed: u64) -> Vec<Fresh> {
    let mut d = Dice(seed * 7919 + 1);
    (0..n).map(|i| {
        let (w, h) = SHAPES[if i % 3 == 0 { d.next() as usize % SHAPES.len() } else { d.next() as usize % 3 }];
        let faces = if d.unit() < 0.5 {
            let size = 0.1 + d.unit() * 0.2;
            let (fw, fh) = (size * h.min(w) as f32 / w as f32, size * h.min(w) as f32 / h as f32);
            (0..1 + d.next() as usize % 3).map(|_| Rect { x: 0.2 + d.unit() * (0.6 - fw), y: 0.1 + d.unit() * (0.6 - fh), w: fw, h: fh }).collect()
        } else { vec![] };
        let c = [d.next() as u8, d.next() as u8, d.next() as u8];
        Fresh { photo: format!("{:012x}{:052x}", seed * 1000 + i as u64 + 1, 0), w, h, taken: 1_780_000_000 + i as i64 * 3600, favourite: d.unit() < 0.1, faces,
            seen: Seen { score: 0.7 + d.unit() * 0.8, color: format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]), focus: (0.3 + d.unit() * 0.4, 0.3 + d.unit() * 0.4) }, ..Fresh::default() }
    }).collect()
}

struct Made;
impl Shelf for Made { fn read(&self, _: &str, _: &str) -> Option<Arc<[u8]>> { None } }
impl Kept for Made { fn sticker(&self, _: &str) -> Option<Arc<[u8]>> { None } }
impl Sources for Made {
    fn photo(&self, t: &Tile, long: u32) -> Result<RgbImage, String> {
        // a picture in the photo's colour: a sky, a hill, and its faces
        let c = t.color.as_deref().and_then(commonty_photos_pieces::colour).unwrap();
        let by = (long.clamp(64, 1600) as f32 / t.w.max(t.h) as f32).min(1.0);
        let (w, h) = ((t.w as f32 * by) as u32, (t.h as f32 * by) as u32);
        Ok(RgbImage::from_fn(w, h, |x, y| {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            for f in &t.faces {
                let (fx, fy) = ((u - f.x - f.w / 2.0) / f.w * 2.0, (v - f.y - f.h / 2.0) / f.h * 2.0);
                let d = fx.hypot(fy);
                if d < 1.0 { return if (fx.abs() - 0.35).hypot(fy + 0.15) < 0.12 || ((fy - 0.35).abs() < 0.06 && fx.abs() < 0.35) { Rgb([60, 40, 40]) } else { Rgb([240, 200, 170]) }; }
            }
            let hill = 0.62 + 0.1 * (u * 7.0 + f32::from(c[0])).sin();
            let l = if v > hill { 0.55 } else { 1.0 - v * 0.35 };
            Rgb([c[0], c[1], c[2]].map(|k| ((f32::from(k) * 0.7 + 70.0) * l).min(255.0) as u8))
        }))
    }
}

fn cut(c: &Collage) -> Vec<String> {
    let mut out = Vec::new();
    for p in &c.pages {
        for cell in cells(p, c.size.aspect()) {
            let t = p.tile(&cell.tile).unwrap();
            let (x, y, w, h) = view_box(t, cell.w, cell.h);
            for f in &t.faces {
                if f.x < x - 1e-3 || f.y < y - 1e-3 || f.x + f.w > x + w + 1e-3 || f.y + f.h > y + h + 1e-3 { out.push(format!("{} {:?}", t.id, (x, y, w, h))); }
            }
        }
    }
    out
}
fn shown(c: &Collage) -> f32 {
    let p = &c.pages[0];
    let all = cells(p, c.size.aspect());
    all.iter().map(|k| { let (_, _, w, h) = view_box(p.tile(&k.tile).unwrap(), k.w, k.h); w.min(1.0) * h.min(1.0) }).sum::<f32>() / all.len() as f32
}

#[test]
fn of_200_automatic_ones_none_cuts_a_face_and_little_else_is_cut() {
    let (mut faces, mut least) = (0, 1.0f32);
    for i in 0..200u64 {
        let n = [1, 2, 3, 4, 5, 7, 9, 12, 20, 30][i as usize % 10];
        let size = ["square", "post", "story", "wide", "a4", "15x10"][(i / 10) as usize % 6];
        let c = Collage::new("", Size::read(size).unwrap(), None, &photos(n, i + 1), 0).unwrap();
        let bad = cut(&c);
        assert!(bad.is_empty(), "collage {i}, {n} photos, {size}: {bad:?}");
        faces += c.pages[0].tiles.iter().map(|t| t.faces.len()).sum::<usize>();
        // one photo of the wrong shape is what it is
        if n > 3 { let s = shown(&c); least = least.min(s); assert!(s > if n > 5 { 0.8 } else { 0.7 }, "collage {i}, {n} photos, {size}: {s} of the photos is seen"); }
    }
    assert!(faces > 800, "{faces}");
    println!("{faces} faces whole; the worst one shows {:.0} % of its photos", least * 100.0);
}

#[test]
fn every_photo_has_its_place_and_none_lies_over_another() {
    for n in [1, 2, 9, 30, 100] {
        let c = Collage::new("", Size::read("post").unwrap(), None, &photos(n, 3), 0).unwrap();
        let all = cells(&c.pages[0], c.size.aspect());
        assert_eq!(all.iter().map(|c| &c.tile).collect::<BTreeSet<_>>().len(), n);
        for (i, a) in all.iter().enumerate() {
            assert!(a.x > -1e-4 && a.y > -1e-4 && a.x + a.w < 1.0001 && a.y + a.h < 1.2501 && a.w > 0.01 && a.h > 0.01, "{a:?}");
            for b in &all[i + 1..] { assert!(a.x + a.w <= b.x + 1e-3 || b.x + b.w <= a.x + 1e-3 || a.y + a.h <= b.y + 1e-3 || b.y + b.h <= a.y + 1e-3, "{a:?} {b:?}"); }
        }
    }
}

#[test]
fn the_first_one_is_there_within_a_second() {
    let t = Instant::now();
    Collage::new("", Size::read("post").unwrap(), None, &photos(30, 5), 0).unwrap();
    let took = t.elapsed();
    println!("30 photos arranged in {took:?}");
    assert!(took.as_millis() < 1000, "{took:?}");
}

#[test]
fn better_photos_are_larger() {
    let (mut good, mut dull) = (0.0, 0.0);
    for seed in 0..10 {
        let mut all = photos(12, seed + 40);
        for (i, p) in all.iter_mut().enumerate() { p.favourite = false; p.faces.clear(); p.seen.score = if i < 3 { 1.6 } else { 0.8 }; }
        let c = Collage::new("", Size::read("a4").unwrap(), None, &all, 0).unwrap();
        for k in cells(&c.pages[0], c.size.aspect()) { if c.pages[0].tiles[..3].iter().any(|t| t.id == k.tile) { good += k.w * k.h / 3.0 } else { dull += k.w * k.h / 9.0 } }
    }
    assert!(good > dull * 1.35, "{good} {dull}");
}

#[test]
fn shuffle_gives_another_and_what_was_placed_stays() {
    let mut c = Collage::new("", Size::read("square").unwrap(), None, &photos(9, 8), 0).unwrap();
    let at = |c: &Collage| cells(&c.pages[0], 1.0).into_iter().map(|k| (k.tile.clone(), k)).collect::<std::collections::BTreeMap<_, _>>();
    let first = at(&c);
    let go = Change::Shuffle { page: "p1".into() };
    c.change(&go, &[], None, 1).unwrap();
    assert!(first.iter().filter(|(k, v)| { let n = &at(&c)[*k]; (n.x - v.x).abs() + (n.y - v.y).abs() > 0.05 }).count() >= 5);
    let two = [1, 4].map(|i| { c.pages[0].tiles[i].placed = true; c.pages[0].tiles[i].id.clone() });
    let (was, mut moved) = (at(&c), 0);
    for _ in 0..8 {
        c.change(&go, &[], None, 1).unwrap();
        let now = at(&c);
        for id in &two { let (a, b) = (&was[id], &now[id]); assert!((a.x - b.x).abs() + (a.y - b.y).abs() + (a.w - b.w).abs() + (a.h - b.h).abs() < 1e-3, "{a:?} {b:?}"); }
        moved += now.iter().filter(|(k, v)| (v.x - was[*k].x).abs() + (v.y - was[*k].y).abs() > 0.02).count();
        assert_eq!(now.len(), 9);
    }
    assert!(moved > 16, "{moved}");
}

// from one way to another and back: the photos, their views, the lines and
// the loose places are as they were
#[test]
fn no_work_is_lost_between_the_ways() {
    let mut c = Collage::new("Rome", Size::read("post").unwrap(), None, &photos(7, 11), 0).unwrap();
    let to = |t: Option<&str>| Change::Template { page: "p1".into(), template: t.map(str::to_string) };
    let free = |on| Change::Free { page: "p1".into(), on };
    let (first, third) = (c.pages[0].tiles[0].id.clone(), c.pages[0].tiles[2].id.clone());
    c.pages[0].tile_mut(&third).unwrap().view = Some(View { x: 0.4, y: 0.6, zoom: 1.5 });
    if let Some(Node::Split { parts, .. }) = &mut c.pages[0].areas[0].tree { parts[0].share *= 1.2; }
    c.pages[0].hand = true;
    let grid = cells(&c.pages[0], c.size.aspect());
    c.change(&to(Some("holiday")), &[], None, 1).unwrap();
    assert!(serde_json::to_string(&c).unwrap().contains("Rome"));
    let holiday = cells(&c.pages[0], c.size.aspect());
    c.change(&free(true), &[], None, 1).unwrap();
    c.pages[0].tile_mut(&first).unwrap().at.as_mut().unwrap().turn = 12.0;
    let loose = cells(&c.pages[0], c.size.aspect());
    c.change(&free(false), &[], None, 1).unwrap();
    assert_eq!(cells(&c.pages[0], c.size.aspect()), holiday);
    c.change(&free(true), &[], None, 1).unwrap();
    assert_eq!(cells(&c.pages[0], c.size.aspect()), loose);
    c.change(&to(None), &[], None, 1).unwrap();
    assert_eq!(cells(&c.pages[0], c.size.aspect()), grid);
    assert_eq!(c.pages[0].tile(&third).unwrap().view, Some(View { x: 0.4, y: 0.6, zoom: 1.5 }));
    // the template's own words went with it
    assert!(c.pages[0].pieces.is_empty());
}

#[test]
fn a_photo_more_or_less_leaves_a_page_made_by_hand_as_it_is() {
    let mut c = Collage::new("", Size::read("square").unwrap(), None, &photos(6, 12), 0).unwrap();
    c.pages[0].hand = true;
    let was = cells(&c.pages[0], 1.0);
    c.change(&Change::Add { page: "p1".into() }, &photos(1, 77), None, 1).unwrap();
    let now = cells(&c.pages[0], 1.0);
    assert_eq!(now.len(), 7);
    assert_eq!(was.iter().filter(|a| now.contains(a)).count(), 5);
    let id = |i: usize| c.pages[0].tiles[i].id.clone();
    let (a, b, seventh) = (id(0), id(1), id(6));
    c.change(&Change::Remove { page: "p1".into(), tile: seventh }, &[], None, 1).unwrap();
    assert_eq!(cells(&c.pages[0], 1.0).len(), 6);
    c.change(&Change::Swap { page: "p1".into(), a: a.clone(), b: b.clone() }, &[], None, 1).unwrap();
    let swapped = cells(&c.pages[0], 1.0);
    let of = |v: &[Cell], id: &str| v.iter().find(|c| c.tile == id).map(|c| (c.x, c.y)).unwrap();
    assert_eq!((of(&swapped, &a), of(&swapped, &b)), (of(&was, &b), of(&was, &a)));
}

#[test]
fn a_change_that_cannot_be_leaves_it_as_it_was() {
    let mut c = Collage::new("", Size::read("square").unwrap(), None, &photos(3, 1), 0).unwrap();
    let was = c.clone();
    for bad in [Change::Template { page: "p1".into(), template: Some("nothing".into()) }, Change::Shuffle { page: "p9".into() }, Change::Remove { page: "p1".into(), tile: "t9".into() },
        Change::Size { size: Size::px(1.0, 1.0) }, Change::RemovePage { page: "p1".into() }] {
        assert!(c.change(&bad, &[], None, 5).is_err(), "{bad:?}");
        assert_eq!(c, was);
    }
    assert!(c.change(&Change::Add { page: "p1".into() }, &photos(MOST_TILES, 1), None, 5).is_err());
    assert_eq!(c, was);
}

// what is read from a device, a window or a program is held to what a
// collage is: no photo by another name, no place twice, no endless tree
#[test]
fn what_is_no_collage_is_refused() {
    let good = serde_json::to_value(Collage::new("", Size::read("square").unwrap(), None, &photos(3, 1), 0).unwrap()).unwrap();
    let read = |v: &serde_json::Value| serde_json::from_value::<Collage>(v.clone()).map_err(|e| e.to_string()).and_then(|c| c.check());
    read(&good).unwrap();
    let mut deep = serde_json::json!("t1");
    for _ in 0..60 { deep = serde_json::json!({ "across": true, "parts": [{ "share": 1, "node": deep }, { "share": 1, "node": "t2" }] }); }
    for (at, v) in [("/pages/0/tiles/0/photo", serde_json::json!("../../key")), ("/pages/0/tiles/0/id", serde_json::json!("t2")), ("/pages/0/areas/0/tree", serde_json::json!("t9")),
        ("/pages/0/areas/0/tree", deep), ("/size/w", serde_json::json!(9e9)), ("/pages/0/gap", serde_json::json!(4)), ("/pages/0/ground", serde_json::json!({ "kind": "color", "color": "url(x)" })), ("/pages", serde_json::json!([]))] {
        let mut bad = good.clone();
        *bad.pointer_mut(at).unwrap() = v;
        assert!(read(&bad).is_err(), "{at}");
    }
}

#[test]
fn what_a_later_version_adds_is_kept() {
    let mut v = serde_json::to_value(Collage::new("", Size::read("square").unwrap(), None, &photos(2, 1), 0).unwrap()).unwrap();
    v["music"] = "a".into();
    v["pages"][0]["motion"] = 3.into();
    v["pages"][0]["tiles"][0]["from"] = 2.into();
    let back = serde_json::to_value(serde_json::from_value::<Collage>(v.clone()).unwrap()).unwrap();
    assert_eq!((&back["music"], &back["pages"][0]["motion"], &back["pages"][0]["tiles"][0]["from"]), (&v["music"], &v["pages"][0]["motion"], &v["pages"][0]["tiles"][0]["from"]));
}

// the same page small and large is the same picture
#[test]
fn a_page_is_the_same_at_any_size() {
    for t in ["holiday", "scrapbook", "film"] {
        let c = Collage::new("", Size::read("square").unwrap(), Some(t), &photos(6, 21), 0).unwrap();
        let (small, large) = (draw(&c, &c.pages[0], 300, false, &Made).unwrap(), draw(&c, &c.pages[0], 1200, false, &Made).unwrap());
        let large = image::imageops::resize(&large, 300, 300, image::imageops::FilterType::Triangle);
        let off = small.pixels().zip(large.pixels()).map(|(a, b)| (0..3).map(|k| u32::from(a.0[k].abs_diff(b.0[k]))).sum::<u32>()).sum::<u32>() as f32 / (300.0 * 300.0 * 3.0);
        assert!(off < 6.0, "{t}: {off}");
    }
}

#[test]
fn a_print_has_300_dots_to_the_inch_and_its_bleed() {
    let mut c = Collage::new("Grandma's \"(birthday)\"", Size::read("10x15").unwrap(), None, &photos(4, 2), 0).unwrap();
    c.size.bleed = 3.0;
    c.pages[0].edge = 0.0;
    let (w, _) = c.size.pixels();
    assert_eq!((w, drawn_size(&c, w)), (1181, (1181, 1772, 35)));
    let img = draw(&c, &c.pages[0], w, true, &Made).unwrap();
    assert_eq!(img.dimensions(), (1181 + 70, 1772 + 70));
    // photos go on into the bleed: no white at its corners
    for (x, y) in [(0, 0), (1250, 0), (0, 1841), (1250, 1841)] { assert_ne!(img.get_pixel(x, y).0, [255; 3], "{x} {y}"); }
    let jpg = jpeg(&img, 92, 300).unwrap();
    let pdf = pdf(&c.title, &c.size, &[(img.width(), img.height(), jpg)]).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    // 106 by 156 mm in points
    assert!(text.contains("/MediaBox [0 0 300.472 442.205]") && text.contains("/TrimBox [8.504 8.504 291.969 433.701]"), "{}", &text[..600]);
    assert!(!text.contains("birthday"));
    let dpi = f64::from(img.width()) / (300.472 / 72.0);
    assert!((dpi - 300.0).abs() < 1.0, "{dpi}");
}

// COLLAGE_LOOK=<folder>: pictures of many, to look at
#[test]
fn every_template_is_drawn_in_every_shape() {
    let look = std::env::var("COLLAGE_LOOK").ok();
    for t in templates() {
        let n = (t.least.max(5)).min(t.most) as usize;
        for size in ["post", "square", "15x10", "story"] {
            let c = Collage::new("", Size::read(size).unwrap(), Some(&t.id), &photos(n, 9), 1_780_000_000).unwrap();
            assert!(cut(&c).len() <= 2, "{} {size}: {:?}", t.id, cut(&c));
            let img = draw(&c, &c.pages[0], if size == "15x10" { 480 } else { 360 }, false, &Made).unwrap();
            if let Some(to) = &look { img.save(format!("{to}/t-{}-{size}.png", t.id)).unwrap(); }
        }
    }
    if let Some(to) = look {
        for n in [1, 2, 3, 4, 5, 9, 30, 100] {
            for size in ["post", "wide", "square"] {
                let c = Collage::new("", Size::read(size).unwrap(), None, &photos(n, 14), 0).unwrap();
                draw(&c, &c.pages[0], 480, false, &Made).unwrap().save(format!("{to}/g-{n}-{size}.png")).unwrap();
            }
        }
        let mut c = Collage::new("", Size::read("square").unwrap(), None, &photos(9, 14), 0).unwrap();
        c.change(&Change::Free { page: "p1".into(), on: true }, &[], None, 0).unwrap();
        c.change(&Change::Shuffle { page: "p1".into() }, &[], None, 0).unwrap();
        c.pages[0].ground = Ground::Photo { tile: None, dim: 0.2 };
        for t in &mut c.pages[0].tiles { t.frame = Some(Frame { color: "#FFFFFF".into(), width: 0.05, foot: 0.0, shadow: true }); }
        draw(&c, &c.pages[0], 700, false, &Made).unwrap().save(format!("{to}/free.png")).unwrap();
    }
}

// two at work at once: what each did is there, whichever way round
#[test]
fn two_who_work_at_once_lose_nothing() {
    use commonty_photos_collage::join;
    let bytes = |c: &Collage| serde_json::to_vec(c).unwrap();
    let all = photos(12, 77);
    let was = Collage::new("Us", Size::px(1080.0, 1350.0), Some("birthday"), &all[..9], 1000).unwrap();
    let page = was.pages[0].id.clone();
    // one adds two photos and moves a word, the other takes a photo out, adds
    // another, writes a title and adds a page
    let (mut a, mut b) = (was.clone(), was.clone());
    a.change(&Change::Add { page: page.clone() }, &all[9..11], None, 1010).unwrap();
    a.pages[0].pieces[0].at.x = 0.25;
    let out = b.pages[0].tiles[2].id.clone();
    b.change(&Change::Remove { page: page.clone(), tile: out.clone() }, &[], None, 1020).unwrap();
    b.change(&Change::Page { after: None }, &all[11..], None, 1020).unwrap();
    b.title = "Us two".into();
    let joined = join(Some(&bytes(&was)), &bytes(&a), &bytes(&b)).unwrap();
    assert_eq!(joined, join(Some(&bytes(&was)), &bytes(&b), &bytes(&a)).unwrap());
    let c: Collage = serde_json::from_slice(&joined).unwrap();
    c.check().unwrap();
    assert_eq!((c.title.as_str(), c.pages.len(), c.changed), ("Us two", 2, 1020));
    assert_eq!(c.pages[0].pieces[0].at.x, 0.25);
    assert!(c.pages[0].tile(&out).is_none());
    for p in &all[9..] { assert!(c.photos().contains(p.photo.as_str()), "a photo added is lost"); }
    assert_eq!(c.pages[0].tiles.len(), 10);
    assert_eq!(cells(&c.pages[0], c.size.aspect()).len(), 10, "each has its place");
    // both add photos, and one another template: every photo is there once
    let (mut a, mut b) = (was.clone(), was.clone());
    a.change(&Change::Add { page: page.clone() }, &all[9..11], None, 1030).unwrap();
    b.change(&Change::Add { page: page.clone() }, &all[10..], None, 1040).unwrap();
    b.change(&Change::Template { page: page.clone(), template: Some("holiday".into()) }, &[], None, 1040).unwrap();
    let c: Collage = serde_json::from_slice(&join(Some(&bytes(&was)), &bytes(&a), &bytes(&b)).unwrap()).unwrap();
    assert_eq!((c.photos().len(), c.pages[0].tiles.len()), (12, 12));
    assert!(c.pages[0].pieces.iter().all(|p| p.by.as_deref() == Some("holiday")), "words of the template that was left");
    // both changed the same: the later
    let (mut a, mut b) = (was.clone(), was.clone());
    (a.title, a.changed) = ("First".into(), 1030);
    (b.title, b.changed) = ("Second".into(), 1040);
    let c: Collage = serde_json::from_slice(&join(Some(&bytes(&was)), &bytes(&a), &bytes(&b)).unwrap()).unwrap();
    assert_eq!(c.title, "Second");
    // one takes a photo away that the other works on: it stays
    let (mut a, mut b) = (was.clone(), was.clone());
    a.change(&Change::Remove { page, tile: out.clone() }, &[], None, 1050).unwrap();
    b.pages[0].tile_mut(&out).unwrap().view = Some(View { x: 0.5, y: 0.5, zoom: 2.0 });
    let c: Collage = serde_json::from_slice(&join(Some(&bytes(&was)), &bytes(&a), &bytes(&b)).unwrap()).unwrap();
    assert_eq!(c.pages[0].tile(&out).unwrap().view.unwrap().zoom, 2.0);
    assert!(join(None, b"x", &bytes(&a)).is_none());
}

// where each photo is, for pages of every kind: the window has the same sums
// (tests/web/collage_cells.test.mjs reads this file too)
#[test]
fn the_window_and_the_device_place_photos_alike() {
    let of = |c: &Collage| {
        let aspect = c.size.aspect();
        c.pages.iter().map(|p| {
            let cells = commonty_photos_collage::cells(p, aspect);
            let views: Vec<_> = cells.iter().map(|x| { let v = commonty_photos_collage::view_box(p.tile(&x.tile).unwrap(), x.w, x.h); [v.0, v.1, v.2, v.3] }).collect();
            serde_json::json!({ "aspect": aspect, "page": p, "cells": cells.iter().map(|c| serde_json::json!([c.tile, c.x, c.y, c.w, c.h, c.turn, c.round])).collect::<Vec<_>>(), "views": views })
        }).collect::<Vec<_>>()
    };
    let mut all = Vec::new();
    for (with, size, n) in [(None, "post", 7), (Some("instant"), "square", 5), (Some("scrapbook"), "wide", 6), (Some("calendar"), "a4", 3)] {
        let mut c = Collage::new("", Size::read(size).unwrap(), with, &photos(n, 3), 1_780_000_000).unwrap();
        c.pages[0].tiles[0].view = Some(commonty_photos_collage::View { x: 0.2, y: 0.9, zoom: 2.5 });
        c.pages[0].tiles[1].view = Some(commonty_photos_collage::View { x: 0.5, y: 0.5, zoom: 0.1 });
        c.pages[0].tiles[2].faces = vec![commonty_photos_core::recipe::Rect { x: 0.7, y: 0.1, w: 0.2, h: 0.3 }];
        all.extend(of(&c));
        if with.is_none() { c.change(&Change::Free { page: "p1".into(), on: true }, &[], None, 1_780_000_000).unwrap(); all.extend(of(&c)); }
    }
    let now = serde_json::json!(all);
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cells.json");
    if std::env::var_os("WRITE_CELLS").is_some() { std::fs::write(path, serde_json::to_string(&now).unwrap() + "\n").unwrap(); }
    let kept: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    for (k, n) in kept.as_array().unwrap().iter().zip(now.as_array().unwrap()) {
        for (a, b) in k["cells"].as_array().unwrap().iter().zip(of(&Collage { title: String::new(), size: Size::px((k["aspect"].as_f64().unwrap() * 1000.0) as f32, 1000.0), pages: vec![serde_json::from_value(k["page"].clone()).unwrap()], made: 0, changed: 0, other: Default::default() })[0]["cells"].as_array().unwrap()) {
            for i in 1..7 { assert!((a[i].as_f64().unwrap() - b[i].as_f64().unwrap()).abs() < 1e-3, "{a} {b}"); }
        }
        assert_eq!(k["cells"].as_array().unwrap().len(), n["cells"].as_array().unwrap().len());
    }
}
