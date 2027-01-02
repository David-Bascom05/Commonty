//! A photo's brighter part (Ultra HDR) goes through an edit with it.
use commonty_photos_core::recipe::{Mark, Point, Recipe, Rect};
use commonty_photos_render::{edited, edited_of, fit, make, Deep};
use commonty_photos_types::{gain, open, Light};

// a grey wall, a lamp four times as bright as white in the left upper quarter
const LAMP: &[u8] = include_bytes!("../../types/tests/files/ultra.jpg");

fn bright(file: &[u8]) -> Light { gain(file).expect("an HDR part").lit(&open(file).unwrap().light()) }
fn at(l: &Light, x: f32, y: f32) -> f32 { l.pixels[((y * l.height as f32) as u32 * l.width + (x * l.width as f32) as u32) as usize * 3 + 1] }
fn near(a: f32, b: f32) -> bool { (a - b).abs() < 0.1 * b.max(0.2) }

#[test]
fn it_is_turned_and_cropped_as_the_photo_is() {
    let l = bright(&edited(LAMP, &Recipe::default()).unwrap());
    assert!(near(at(&l, 0.2, 0.2), 4.0) && near(at(&l, 0.8, 0.2), 0.2));
    let l = bright(&edited(LAMP, &Recipe { turns: 1, ..Default::default() }).unwrap());
    assert_eq!((l.width, l.height), (64, 96));
    assert!(near(at(&l, 0.8, 0.2), 4.0) && near(at(&l, 0.2, 0.2), 0.2));
    let l = bright(&edited(LAMP, &Recipe { flip: true, ..Default::default() }).unwrap());
    assert!(near(at(&l, 0.8, 0.2), 4.0) && near(at(&l, 0.2, 0.2), 0.2));
    // the lamp is the right half of what is left
    let l = bright(&edited(LAMP, &Recipe { crop: Some(Rect { x: 0.25, y: 0.0, w: 0.5, h: 0.4 }), ..Default::default() }).unwrap());
    assert!(near(at(&l, 0.2, 0.5), 4.0) && near(at(&l, 0.8, 0.5), 0.2), "{} {}", at(&l, 0.2, 0.5), at(&l, 0.8, 0.5));
    // cropped away: nothing is brighter than white
    assert!(gain(&edited(LAMP, &Recipe { crop: Some(Rect { x: 0.6, y: 0.0, w: 0.4, h: 0.3 }), ..Default::default() }).unwrap()).is_none());
}

#[test]
fn a_tool_keeps_it() {
    let darker: Recipe = serde_json::from_value(serde_json::json!({ "tools": { "exposure": { "v": 1, "amount": -1.0 } } })).unwrap();
    let l = bright(&edited(LAMP, &darker).unwrap());
    // half the light, and as many times the white beside it as before
    assert!(near(at(&l, 0.2, 0.2), 2.0) && near(at(&l, 0.8, 0.2), 0.1), "{} {}", at(&l, 0.2, 0.2), at(&l, 0.8, 0.2));
}

// cut in the middle of one of its places, it still lies on what it makes bright
#[test]
fn a_cut_between_its_places_moves_nothing() {
    let wall = commonty_photos_types::Light { width: 800, height: 600, pixels: vec![0.5; 800 * 600 * 3] };
    let jpeg = commonty_photos_types::write(&wall, commonty_photos_types::Space::Srgb, commonty_photos_types::Format::Jpeg(95)).unwrap();
    // eight of the photo's pixels a place, the right half brighter
    let stops = (0..100 * 75).map(|i| [if i % 100 >= 50 { 2.0 } else { 0.0 }; 3]).collect();
    let file = gain(LAMP).unwrap().with(100, 75, stops).beside(&jpeg).unwrap();
    let edge = |l: &Light| (0..l.width).find(|x| l.pixels[((l.height / 2 * l.width + x) * 3) as usize] > 1.0).unwrap();
    let before = edge(&bright(&file));
    for left in [100, 101, 102, 103, 104, 105, 106, 107] {
        let crop = Some(Rect { x: left as f32 / 800.0, y: 0.0, w: 0.75, h: 1.0 });
        let after = edge(&bright(&edited(&file, &Recipe { crop, ..Default::default() }).unwrap()));
        assert!((after + left).abs_diff(before) <= 1, "cut at {left}: {} and {before}", after + left);
    }
}

// Threat: what is hidden in the photo is seen in the small picture beside it
#[test]
fn what_is_hidden_is_hidden_in_it_too() {
    // the lamp's edge runs through the middle of both
    let part = Rect { x: 0.3, y: 0.1, w: 0.4, h: 0.3 };
    let blurred = gain(&edited(LAMP, &Recipe { markup: vec![Mark::Blur { rect: part, size: 0.2 }], ..Default::default() }).unwrap()).unwrap();
    let row = |g: &commonty_photos_types::Gain, x: f32| g.stops[(g.height / 4 * g.width + (x * g.width as f32) as u32) as usize][0];
    let before = gain(LAMP).unwrap();
    assert!(row(&before, 0.45) - row(&before, 0.55) > 1.5, "an edge is there");
    assert!((row(&blurred, 0.45) - row(&blurred, 0.55)).abs() < 0.5, "{} {}", row(&blurred, 0.45), row(&blurred, 0.55));
    // and round it all is as it was
    assert!((row(&blurred, 0.1) - row(&before, 0.1)).abs() < 0.1);

    let pen = Mark::Pen { points: vec![Point { x: 0.3, y: 0.25 }, Point { x: 0.7, y: 0.25 }], color: "#000000".into(), width: 0.2, highlighter: false, opacity: None };
    let covered = gain(&edited(LAMP, &Recipe { markup: vec![pen], ..Default::default() }).unwrap()).unwrap();
    for x in [0.35, 0.45, 0.55, 0.65] { assert!(row(&covered, x).abs() < 0.05, "a pen's black shines at {x}: {}", row(&covered, x)); }
    assert!((row(&covered, 0.1) - row(&before, 0.1)).abs() < 0.1);
}

// Threat: the same, by a cover. What is under it changes nothing of the small
// picture, whether the cover has a colour or looks like what is round it
#[test]
fn what_is_covered_is_in_no_part_of_it() {
    use commonty_photos_types::{write, Format, Space};
    let (before, jpeg) = (gain(LAMP).unwrap(), write(&open(LAMP).unwrap().light(), Space::Srgb, Format::Jpeg(95)).unwrap());
    let part = (0.2, 0.2, 0.4, 0.4);
    let inside = |i: usize, more: f32| {
        let (x, y) = ((i as u32 % before.width) as f32 / before.width as f32, (i as u32 / before.width) as f32 / before.height as f32);
        x > part.0 + more && x < part.0 + part.2 - more && y > part.1 + more && y < part.1 + part.3 - more
    };
    let with = |secret: f32| before.with(before.width, before.height, before.stops.iter().enumerate().map(|(i, s)| if inside(i, 0.05) { [secret; 3] } else { *s }).collect()).beside(&jpeg).unwrap();
    for color in [serde_json::json!(null), serde_json::json!("#000000")] {
        let mut mark = serde_json::json!({ "kind": "cover", "rect": { "x": part.0, "y": part.1, "w": part.2, "h": part.3 }, "color": color });
        if color.is_null() { mark.as_object_mut().unwrap().remove("color"); }
        let recipe = Recipe { markup: vec![serde_json::from_value(mark).unwrap()], ..Default::default() };
        let shown = |secret: f32| { let g = gain(&edited(&with(secret), &recipe).unwrap()).unwrap(); assert_eq!((g.width, g.height), (before.width, before.height)); g.stops };
        for (i, (a, b)) in shown(0.0).iter().zip(shown(2.0)).enumerate() { assert!((a[1] - b[1]).abs() < 0.25, "{color}: {} beside {} at {i}, and 2 is hidden", a[1], b[1]); }
    }
}

// what an open photo is shown by has it, whole and zoomed in; the grid never
#[test]
fn an_open_photo_is_shown_with_it_and_the_grid_without() {
    // one that says it beside, and one whose own light goes past white
    for file in [LAMP, &include_bytes!("../../types/tests/files/pq.jxl")[..]] {
        let r = make(file).unwrap();
        let most = |f: &[u8]| gain(f).map_or(0.0, |g| g.stops.iter().map(|s| s[1]).fold(0.0, f32::max));
        let all = most(&r.screen);
        assert!(all > 1.9 && (most(&r.half) - all).abs() < 0.1 && (most(&fit(&r.screen, 40, 40).unwrap()) - all).abs() < 0.1);
        assert!(gain(&r.grid).is_none() && gain(&r.grid2x).is_none());
        assert!((most(&Deep::open(file).unwrap().piece(0, 0, 0).unwrap()) - all).abs() < 0.2);
    }
    // the part of each piece is the photo's there
    let wall = Light { width: 1100, height: 600, pixels: vec![0.3; 1100 * 600 * 3] };
    let jpeg = commonty_photos_types::write(&wall, commonty_photos_types::Space::Srgb, commonty_photos_types::Format::Jpeg(95)).unwrap();
    let stops = (0..275 * 150).map(|i| [if i % 275 >= 200 { 2.0 } else { 0.0 }; 3]).collect();
    let file = gain(LAMP).unwrap().with(275, 150, stops).beside(&jpeg).unwrap();
    for deep in [Deep::open(&file).unwrap(), Deep::edited(&file, &Recipe { turns: 2, ..Default::default() }).unwrap()] {
        let turned = gain(&deep.piece(0, 0, 0).unwrap()).is_some();
        let right = deep.piece(0, 1, 0).unwrap();
        if turned { assert!(gain(&right).is_none()); continue; }
        // from 800 of the photo on, 288 of the second piece
        let l = bright(&right);
        assert!(near(at(&l, 280.0 / 513.0, 0.5), 0.3) && near(at(&l, 300.0 / 513.0, 0.5), 1.2), "{} {}", at(&l, 280.0 / 513.0, 0.5), at(&l, 300.0 / 513.0, 0.5));
    }
}

// Threat: a screen's picture of a photo that hides something, its HDR part uncovered
#[test]
fn a_screens_picture_hides_the_same() {
    let screen = make(LAMP).unwrap().screen;
    let r = Recipe { markup: vec![Mark::Blur { rect: Rect { x: 0.3, y: 0.1, w: 0.4, h: 0.3 }, size: 0.2 }], ..Default::default() };
    for f in [edited_of(&screen, &r, (96, 64)).unwrap(), Deep::edited(LAMP, &r).unwrap().piece(0, 0, 0).unwrap()] {
        let g = gain(&f).unwrap();
        let at = |x: f32| g.stops[(g.height / 4 * g.width + (x * g.width as f32) as u32) as usize][0];
        assert!((at(0.45) - at(0.55)).abs() < 0.5, "{} {}", at(0.45), at(0.55));
    }
}
