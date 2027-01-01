//! What the shared fonts promise (docs/design/app.md, Fonts)
use commonty_fonts::*;
use sha2::{Digest, Sha256};
use std::sync::Arc;

fn style(font: &str) -> Style<'_> { Style { font, weight: 700, size: 40.0, align: Align::Left, line: 1.2, spacing: 0.0, curve: 0.0 } }
fn ink() -> Ink { Ink { color: [0, 0, 0, 255], ..Default::default() } }
fn here(f: &File) -> Option<&'static [u8]> { if let Where::Here(b) = f.at { Some(b) } else { None } }
fn files() -> impl Iterator<Item = (&'static Family, &'static File)> { families().iter().flat_map(|f| f.files.iter().map(move |x| (f, x))) }
fn cover(d: &Drawn) -> f32 { d.rgba.chunks(4).map(|p| f32::from(p[3]) / 255.0).sum() }

#[test]
fn every_file_is_the_one_its_readme_and_sums_name() {
    let sums = include_str!("../SHA256SUMS");
    let readme = include_str!("../README.md");
    for (f, file) in files() {
        assert!(readme.contains(&format!("| {} |", file.name)), "{} has no row in README.md", file.name);
        match file.at {
            Where::Here(b) => assert!(f.id == "public-sans" || sums.contains(&format!("{}  files/{}.ttf", hex::encode(Sha256::digest(b)), file.name)), "{}", file.name),
            Where::Fetched { size, sha256 } => assert!(size > 1 << 20 && sums.contains(&format!("{sha256}  release/{}.ttf", file.name)), "{}", file.name),
        }
    }
    assert_eq!(hex::encode(Sha256::digest(PUBLIC_SANS)), "bff1cde2f25f1e4a546de45b8842803be3fb714f22a57a3aae3fc13596db16b0");
}

#[test]
fn the_list_has_what_it_is_there_for() {
    let has = |s: Script, k: Kind| families().iter().any(|f| f.kind == k && f.scripts.contains(&s));
    for k in [Kind::Sans, Kind::Serif, Kind::Rounded, Kind::Condensed, Kind::Typewriter, Kind::Handwriting, Kind::Brush, Kind::Poster, Kind::Comic] { assert!(has(Script::Latin, k), "{k:?}"); }
    for k in [Kind::Sans, Kind::Serif, Kind::Handwriting, Kind::Poster] { assert!(has(Script::Chinese, k), "{k:?}"); }
    for s in [Script::Japanese, Script::Korean, Script::Arabic, Script::Hebrew, Script::Cyrillic, Script::Greek] { assert!(has(s, Kind::Sans), "{s:?}"); }
    let mut ids: Vec<_> = families().iter().map(|f| f.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), families().len());
}

// what it says it draws it has, each letter from the font itself
#[test]
fn each_font_reads_and_has_the_letters_it_names() {
    for (f, file) in files() {
        let Some(b) = here(file) else { continue };
        let own = check(b).unwrap_or_else(|e| panic!("{}: {e}", file.name));
        assert!(own.weights.0 <= file.weights.0 && file.weights.1 <= own.weights.1 || f.files.len() > 1 || file.weights.0 == file.weights.1, "{}: {own:?}", file.name);
        let face = rustybuzz::ttf_parser::Face::parse(b, 0).unwrap();
        for s in f.scripts {
            let text = match s { Script::Latin => "AZaz09é&!", Script::Cyrillic => "ЖжЯя", Script::Greek => "Ωλ", Script::Hebrew => "אש", Script::Arabic => "عربي", _ => "" };
            for c in text.chars() { assert!(face.glyph_index(c).is_some(), "{} lacks {c}", file.name); }
        }
    }
}

#[test]
fn a_letter_a_font_lacks_comes_from_one_that_has_it_and_what_nobody_has_is_said() {
    let mut s = style("anton");
    let plain = lay("λ", &s, &Bare).unwrap();
    assert!(plain.missing.is_empty() && plain.width > 10.0);
    s.font = "inter";
    let own = lay("λ", &s, &Bare).unwrap();
    assert!(plain.width == own.width && (cover(&draw(&plain, &ink(), 0.0).unwrap()) - cover(&draw(&own, &ink(), 0.0).unwrap())).abs() < 2.0, "the same letter, from Inter");
    let l = lay("A 你好", &style("lora"), &Bare).unwrap();
    assert_eq!((l.missing, l.wanted, l.instead), (vec!['你', '好'], vec!["noto-sans-sc"], None));
    assert_eq!(lay("かな字", &style("lora"), &Bare).unwrap().wanted, ["noto-sans-jp"]);
    assert_eq!(lay("한", &style("lora"), &Bare).unwrap().wanted, ["noto-sans-kr"]);
    // one not here is drawn in the nearest of its kind, and both are said
    let l = lay("Hi", &style("ma-shan-zheng"), &Bare).unwrap();
    assert_eq!((l.instead, &l.wanted[..]), (Some("caveat"), &["ma-shan-zheng"][..]));
    assert_eq!(lay("Hi", &style("somebody's"), &Bare).unwrap().instead, Some("public-sans"));
}

#[test]
fn a_font_from_the_shelf_is_drawn_with() {
    struct One(Arc<[u8]>);
    impl Shelf for One { fn read(&self, id: &str, _: &str) -> Option<Arc<[u8]>> { (id == "mine").then(|| self.0.clone()) } }
    let lobster = here(family("lobster").unwrap().file(400)).unwrap();
    let l = lay("Hello", &style("mine"), &One(lobster.into())).unwrap();
    assert!(l.instead.is_none());
    assert_eq!(draw(&l, &ink(), 0.0).unwrap(), draw(&lay("Hello", &style("lobster"), &Bare).unwrap(), &ink(), 0.0).unwrap());
}

#[test]
fn lines_weight_room_and_sides_are_as_asked() {
    let s = style("inter");
    let l = |t: &str, s: &Style| lay(t, s, &Bare).unwrap();
    let (one, two) = (l("Wide words", &s), l("Wide words\ni", &s));
    assert_eq!((one.height, two.height, one.width), (48.0, 96.0, two.width));
    assert!((l("Wide words", &Style { spacing: 0.1, ..s.clone() }).width - one.width - 9.0 * 4.0).abs() < 0.1, "none after the last letter");
    let dark = |w| cover(&draw(&l("Wide", &Style { weight: w, ..s.clone() }), &ink(), 0.0).unwrap());
    assert!(dark(900) > 1.5 * dark(300));
    // the short line at the left, in the middle, at the right
    let first = |align| {
        let d = draw(&l("i\nWide words", &Style { align, ..s.clone() }), &ink(), 0.0).unwrap();
        let half = -d.top as usize; // the box's middle: between the lines
        (0..d.width as usize).find(|x| (0..half).any(|y| d.rgba[(y * d.width as usize + x) * 4 + 3] > 99)).unwrap() as f32 + d.left as f32 + one.width / 2.0
    };
    let (a, b, c) = (first(Align::Left), first(Align::Middle), first(Align::Right));
    assert!(a < 8.0 && (b - one.width / 2.0).abs() < 9.0 && c > one.width - 14.0, "{a} {b} {c}");
    // right to left: the first word is at the right, and a number in it reads on
    let wide = |t: &str| l(t, &s).width;
    assert!((wide("שלום 12 abc") - wide("שלום") - wide("12") - wide("abc") - 2.0 * wide("a b") + 2.0 * (wide("a") + wide("b"))).abs() < 2.0);
}

#[test]
fn a_curve_bends_the_words_and_keeps_every_letter() {
    let s = style("inter");
    let flat = lay("Round we go", &s, &Bare).unwrap();
    for curve in [0.25, -0.25, 1.0] {
        let bent = lay("Round we go", &Style { curve, ..s.clone() }, &Bare).unwrap();
        assert!(bent.width < flat.width && bent.height > flat.height, "{curve}: {} {}", bent.width, bent.height);
        let (a, b) = (cover(&draw(&flat, &ink(), 0.0).unwrap()), cover(&draw(&bent, &ink(), 0.0).unwrap()));
        assert!((a - b).abs() < a * 0.03, "{curve}: as much ink, {a} {b}");
    }
}

#[test]
fn outline_shadow_and_ground_are_painted_under_the_words_in_their_order() {
    let l = lay("I", &style("inter"), &Bare).unwrap();
    let red = [255, 0, 0, 255];
    let at = |d: &Drawn, x: i32, y: i32| { let i = ((y - d.top) * d.width as i32 + x - d.left) as usize * 4; [d.rgba[i], d.rgba[i + 1], d.rgba[i + 2], d.rgba[i + 3]] };
    let d = draw(&l, &Ink { outline: Some((red, 6.0)), ..ink() }, 0.0).unwrap();
    assert_eq!((at(&d, 0, 0), at(&d, 7, 0)), ([0, 0, 0, 255], red));
    // it reaches as far as asked, and no further
    let reach = (0..40).take_while(|&x| at(&d, x, 0)[3] > 127).count() as i32;
    let bare = draw(&l, &ink(), 0.0).unwrap();
    let edge = (0..40).take_while(|&x| at(&bare, x, 0)[3] > 127).count() as i32;
    assert_eq!(reach - edge, 6);
    let d = draw(&l, &Ink { shadow: Some((red, 20.0, 0.0, 0.0)), ..ink() }, 0.0).unwrap();
    assert_eq!((at(&d, 0, 0), at(&d, 20, 0)), ([0, 0, 0, 255], red));
    let d = draw(&l, &Ink { ground: Some((red, 10.0, 4.0)), ..ink() }, 0.0).unwrap();
    assert_eq!((at(&d, 0, 0), at(&d, l.width as i32 / 2 + 8, 0)), ([0, 0, 0, 255], red));
    // turned a quarter: as high as it was wide
    let t = draw(&l, &ink(), 90.0).unwrap();
    assert!(t.width > t.height && t.width.abs_diff(bare.height) <= 2, "{} {}", t.width, bare.height);
    assert!(draw(&l, &Ink { outline: Some((red, f32::NAN)), ..ink() }, 0.0).is_err());
}

// a threat (app.md, Fonts): a font made to harm. Cut short, bytes changed, sizes
// that lie: refused or read, never a fall, and never long
#[test]
fn a_hostile_font_is_refused_or_read_and_never_brings_it_down() {
    let whole = here(family("amatic-sc").unwrap().file(400)).unwrap();
    for bad in [&b""[..], b"wOF2aaaa", b"ttcfaaaa", b"<svg/>", &whole[..200], &whole[..whole.len() / 2]] { assert!(check(bad).is_err()); }
    assert!(check(&vec![0; OWN_MOST + 1]).unwrap_err().contains("30 MB"));
    let mut seed = 7u32;
    let mut next = || { seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (seed >> 8) as usize };
    let mut read = 0;
    for _ in 0..400 {
        let mut b = whole.to_vec();
        for _ in 0..1 + next() % 8 {
            // as often among the tables' names and places as in the letters
            let at = if next() % 2 == 0 { next() % 400 } else { next() % b.len() };
            b[at] = next() as u8;
        }
        if check(&b).is_err() { continue; }
        read += 1;
        struct One(Arc<[u8]>);
        impl Shelf for One { fn read(&self, _: &str, _: &str) -> Option<Arc<[u8]>> { Some(self.0.clone()) } }
        if let Ok(l) = lay("Hamburg שלום", &style("x"), &One(b.into())) { let _ = draw(&l, &ink(), 10.0); }
    }
    assert!(read > 20, "some are still read: {read}");
}

#[test]
fn what_cannot_be_drawn_is_an_error() {
    let s = style("inter");
    for bad in [Style { size: f32::NAN, ..s.clone() }, Style { size: 1e9, ..s.clone() }, Style { line: 0.0, ..s.clone() }, Style { curve: 2.0, ..s.clone() }] { assert!(lay("a", &bad, &Bare).is_err()); }
    assert!(lay(&"a".repeat(2001), &s, &Bare).is_err() && lay(&"\n".repeat(100), &s, &Bare).is_err());
    assert_eq!(draw(&lay("", &s, &Bare).unwrap(), &ink(), 0.0).unwrap(), Drawn::default());
}

/// What the window is held to (tests/window/fonts.mjs draws the same words with the same files): each font's words,
/// how wide they are, and how much ink is in each of 12 by 4 parts of their box. `FONTS_WRITE=1` writes it anew
#[test]
fn what_each_font_draws_is_what_the_window_was_held_to() {
    let mut rows = Vec::new();
    for (f, file) in files() {
        if here(file).is_none() { continue; }
        let text = if f.scripts.contains(&Script::Arabic) { "Cairo مرحبا" } else if f.scripts.contains(&Script::Hebrew) { "Hey שלום" } else if f.scripts.contains(&Script::Cyrillic) { "Waves & Солнце" } else { "Waves & fjord" };
        for weight in std::collections::BTreeSet::from([file.weights.0.max(400).min(file.weights.1), file.weights.1]) {
            let l = lay(text, &Style { weight, size: 64.0, ..style(f.id) }, &Bare).unwrap();
            assert!(l.missing.is_empty(), "{}", f.name);
            let d = draw(&l, &ink(), 0.0).unwrap();
            let (cw, ch) = (l.width / 12.0, l.height / 4.0);
            let mut parts = [0f32; 48];
            for (i, p) in d.rgba.chunks(4).enumerate() {
                let (x, y) = ((i as u32 % d.width) as i32 + d.left, (i as u32 / d.width) as i32 + d.top);
                let (c, r) = (((x as f32 + 0.5 + l.width / 2.0) / cw).clamp(0.0, 11.0) as usize, ((y as f32 + 0.5 + l.height / 2.0) / ch).clamp(0.0, 3.0) as usize);
                parts[r * 12 + c] += f32::from(p[3]) / 255.0;
            }
            let parts: Vec<String> = parts.iter().map(|v| format!("{}", v.round())).collect();
            rows.push(format!("{{\"file\":\"{}\",\"weight\":{weight},\"text\":\"{text}\",\"width\":{:.1},\"ink\":[{}]}}", file.name, l.width, parts.join(",")));
        }
    }
    let now = format!("[\n{}\n]\n", rows.join(",\n"));
    let at = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/drawn.json");
    if std::env::var_os("FONTS_WRITE").is_some() { std::fs::write(at, &now).unwrap(); }
    assert!(now == std::fs::read_to_string(at).unwrap(), "the fonts are drawn otherwise: look at it, and hold the window to it again");
}

// an outline follows the letters: the corners of their box stay empty
#[test]
fn an_outline_follows_the_letters() {
    for (text, font) in [("A   A", "anton"), ("o", "inter")] {
        let laid = lay(text, &Style { font, weight: 400, size: 120.0, align: Align::Middle, line: 1.2, spacing: 0.0, curve: 0.0 }, &Bare).unwrap();
        for degrees in [0.0, -5.0] {
            let d = draw(&laid, &Ink { color: [0, 0, 0, 255], outline: Some(([255, 0, 0, 255], 5.0)), ..Ink::default() }, degrees).unwrap();
            let ink = d.rgba.chunks_exact(4).filter(|p| p[3] > 0).count();
            assert!(ink * 4 < d.rgba.len() / 4 * 3, "{text} {degrees}: {ink} of {}", d.rgba.len() / 4);
            assert_eq!(d.rgba[3], 0);
        }
    }
}
