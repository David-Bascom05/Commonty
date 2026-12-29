//! Pictures the page itself draws, moved and taken out, as another program sees them
mod support;
use commonty_pdf::{Cancel, Document};
use commonty_pdf_edit::{pictures, shift, Bounds, Refused};
use support::{open, stream, table};

// four dots: red and green over blue and yellow
const DOTS: &str = "FF000000C0000000FFFFFF00>";
const COLORS: [[u8; 3]; 4] = [[255, 0, 0], [0, 192, 0], [0, 0, 255], [255, 255, 0]];

fn objects(content: &str, more: &str) -> Vec<(usize, String)> {
    let s = |d: &str, b: &str| format!("<< {d} /Length {} >>\nstream\n{b}\nendstream", b.len());
    vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
        (3, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 600] {more} /Contents 4 0 R /Resources << /XObject << /Im 5 0 R /Mask 6 0 R >> /ExtGState << /G 7 0 R /S 8 0 R >> /Font << /F 9 0 R >> >> >>")),
        (4, s("", content)),
        (5, s("/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /ASCIIHexDecode", DOTS)),
        (6, s("/Type /XObject /Subtype /Image /Width 8 /Height 1 /ImageMask true /BitsPerComponent 1 /Filter /ASCIIHexDecode", "00>")),
        (7, "<< /ca 1 >>".into()),
        (8, "<< /SMask << /S /Luminosity /G 10 0 R >> >>".into()),
        (9, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into()),
        (10, s("/Type /XObject /Subtype /Form /BBox [0 0 400 600] /Group << /S /Transparency /CS /DeviceGray >>", "1 g 0 0 400 600 re f")),
    ]
}
fn found(d: &Document) -> Vec<Bounds> {
    let c = Cancel::new();
    pictures(d, &d.pages(&c).unwrap()[0], &c).unwrap()
}
// as poppler draws it, two dots to a point
fn drawn(d: &Document) -> (usize, Vec<u8>) {
    let f = std::env::temp_dir().join(format!("commonty-shifted-{}-{:?}.pdf", std::process::id(), std::thread::current().id()));
    std::fs::write(&f, d.data()).unwrap();
    let out = std::process::Command::new("pdftoppm").args(["-r", "144", "-cropbox"]).arg(&f).output().unwrap().stdout;
    std::fs::remove_file(&f).unwrap();
    let head = out.iter().enumerate().filter(|(_, b)| **b == b'\n').nth(2).unwrap().0 + 1;
    let w = String::from_utf8_lossy(&out[..head]).split_whitespace().nth(1).unwrap().parse().unwrap();
    (w, out[head..].to_vec())
}
fn dot((w, p): &(usize, Vec<u8>), x: f64, y: f64) -> [u8; 3] {
    let i = ((y * 2.0) as usize * w + (x * 2.0) as usize) * 3;
    [p[i], p[i + 1], p[i + 2]]
}
// the colours at a quarter from each corner of a box
fn four(p: &(usize, Vec<u8>), b: Bounds) -> [[u8; 3]; 4] {
    [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)].map(|(x, y)| dot(p, b[0] + (b[2] - b[0]) * x, b[1] + (b[3] - b[1]) * y))
}
const TO: Bounds = [200.0, 400.0, 360.0, 480.0];
const WHITE: [u8; 3] = [255; 3];
const WORDS: &str = "BT /F 20 Tf 40 40 Td (Words) Tj ET";

#[test]
fn a_picture_moves_as_it_is_from_the_ways_programs_put_them() {
    let c = Cancel::new();
    let round = "100 450 m 100 477.6 77.6 500 50 500 c 22.4 500 0 477.6 0 450 c 0 422.4 22.4 400 50 400 c 77.6 400 100 422.4 100 450 c h";
    for (how, was, content) in [
        ("plain", [40.0, 100.0, 140.0, 200.0], "q 100 0 0 100 40 400 cm /Im Do Q".to_string()),
        ("with no state kept", [40.0, 100.0, 140.0, 200.0], "100 0 0 100 40 400 cm /Im Do 0.01 0 0 0.01 -0.4 -4 cm".into()),
        ("on a page that is cut off at its edges", [40.0, 100.0, 140.0, 200.0], "0 0 400 600 re W n q 100 0 0 100 40 400 cm /Im Do Q".into()),
        ("in a box of its own", [40.0, 100.0, 140.0, 200.0], "q 40 400 100 100 re W* n q 100 0 0 100 40 400 cm /Im Do Q Q".into()),
        ("in a box drawn as lines", [40.0, 100.0, 140.0, 200.0], "q 1 0 0 1 40 400 cm 0 0 m 100 0 l 100 100 l 0 100 l h W n /G gs 100 0 0 100 0 0 cm /Im Do Q".into()),
        ("cut off by a box", [65.0, 125.0, 115.0, 175.0], "q 65 425 50 50 re W n q 100 0 0 100 40 400 cm /Im Do Q Q".into()),
        ("cut off by a round path", [40.0, 100.0, 140.0, 200.0], format!("q 1 0 0 1 40 0 cm q {round} W n 100 0 0 100 0 400 cm /Im Do Q Q")),
        ("written in the page", [40.0, 100.0, 140.0, 200.0], format!("q 100 0 0 100 40 400 cm BI /W 2 /H 2 /CS /RGB /BPC 8 /F /AHx ID {DOTS} EI Q")),
        ("after other things in its box", [40.0, 100.0, 140.0, 200.0], "q 40 400 100 100 re W n 0.5 g 40 400 100 100 re f q 100 0 0 100 40 400 cm /Im Do Q Q".into()),
        ("before other things in its box", [40.0, 100.0, 140.0, 200.0], "q 40 400 100 100 re W n q 100 0 0 100 40 400 cm /Im Do Q 1 g 40 400 3 3 re f Q".into()),
    ] {
        for f in [table(&objects(&format!("{content}\n{WORDS}"), "")), stream(&objects(&format!("{content}\n{WORDS}"), ""))] {
            let d = open(f);
            let there = found(&d);
            assert!(there.len() == 1 && there[0].iter().zip(was).all(|(a, b)| (a - b).abs() < 0.01), "{how}: {there:?}");
            let new = open(shift(&d, &[(0, 0, Some(TO))], &c).unwrap_or_else(|e| panic!("{how}: {e}")).data().to_vec());
            let p = drawn(&new);
            assert_eq!(four(&p, TO), COLORS, "{how}");
            // a corner is there, or is not, as it was
            assert_eq!(dot(&p, TO[0] + 2.0, TO[1] + 2.0) == WHITE, how.contains("round"), "{how}");
            if !how.starts_with("after") && !how.starts_with("before") {
                assert_eq!(four(&p, was), [WHITE; 4], "{how}");
            }
            assert_eq!(found(&new).len(), 1, "{how}");
            assert!(new.page_text(&new.pages(&c).unwrap()[0], &c).unwrap().lines().len() == 1, "{how}");
            // and once more, back to where it was
            let back = open(shift(&new, &[(0, 0, Some(was))], &c).unwrap().data().to_vec());
            assert_eq!(four(&drawn(&back), was), COLORS, "{how}");
            // taken out it is gone, its dots too
            let none = open(shift(&d, &[(0, 0, None)], &c).unwrap().data().to_vec());
            let said = none.page_content(&none.pages(&c).unwrap()[0], &c).unwrap();
            assert!(found(&none).is_empty() && !said.windows(12).any(|w| w == b"FF000000C000"), "{how}");
            // (written in the page, the file has the same dots a second time, unused from the start)
            assert_eq!(none.data().windows(12).any(|w| w == b"FF000000C000"), how.starts_with("written"), "{how}");
        }
    }
}

#[test]
fn turned_pages_and_turned_pictures_keep_their_way_up() {
    let c = Cancel::new();
    for (more, content) in [("/Rotate 90", "q 100 0 0 100 40 400 cm /Im Do Q"), ("/Rotate 270 /CropBox [20 30 380 570]", "q 100 0 0 100 40 400 cm /Im Do Q"), ("/Rotate 180", "q 40 400 100 100 re W n 0 100 -100 0 140 400 cm /Im Do Q"), ("", "q 0 -100 100 0 40 500 cm /Im Do Q"), ("", "q 70 70 -70 70 150 300 cm /Im Do Q")] {
        let d = open(table(&objects(content, more)));
        let was = found(&d)[0];
        // towards the middle of the page, and larger
        let (x, y) = (if was[0] > 200.0 { -90.0 } else { 60.0 }, if was[1] > 200.0 { -90.0 } else { 60.0 });
        let to = [was[0] + x, was[1] + y, was[2] + x + 30.0, was[3] + y + 20.0];
        let new = open(shift(&d, &[(0, 0, Some(to))], &c).unwrap().data().to_vec());
        assert_eq!(four(&drawn(&d), was), four(&drawn(&new), to), "{more} {content}");
    }
}

#[test]
fn several_move_at_once_and_what_cannot_is_refused() {
    let c = Cancel::new();
    let d = open(table(&objects("q 50 0 0 50 10 500 cm /Im Do Q q 60 500 60 60 re W n q 50 0 0 50 60 500 cm /Im Do Q q 50 0 0 50 70 510 cm /Im Do Q Q", "")));
    assert_eq!(found(&d).len(), 3);
    let new = open(shift(&d, &[(0, 0, None), (0, 2, Some([200.0, 300.0, 240.0, 340.0]))], &c).unwrap().data().to_vec());
    assert_eq!(found(&new).len(), 2);
    assert_eq!(four(&drawn(&new), [200.0, 300.0, 240.0, 340.0]), COLORS);
    // the other data stays, as two are still shown
    assert!(new.data().windows(12).any(|w| w == b"FF000000C000"));
    let to = Some(TO);
    let hemmed = "q 40 400 100 100 re W n 1 g 40 400 9 9 re f q 100 0 0 100 40 400 cm /Im Do Q 1 g 40 400 3 3 re f Q";
    for content in [hemmed, "q 40 400 100 100 re W n /S gs 100 0 0 100 40 400 cm /Im Do Q", "q 40 400 100 100 re W n 1 0 0 rg 100 0 0 100 40 400 cm /Mask Do Q", "40 400 100 100 re W n 100 0 0 100 40 400 cm /Im Do"] {
        let d = open(table(&objects(content, "")));
        assert!(matches!(shift(&d, &[(0, 0, to)], &c), Err(Refused::Cannot(_))), "{content}");
        assert!(found(&shift(&d, &[(0, 0, None)], &c).unwrap()).is_empty());
    }
    for bad in [[0.0, 0.0, 2.0, 50.0], [350.0, 0.0, 450.0, 50.0], [f64::NAN, 0.0, 50.0, 50.0], [90.0, 90.0, 40.0, 40.0]] {
        assert_eq!(shift(&d, &[(0, 0, Some(bad))], &c).err(), Some(Refused::OffPage));
    }
    assert_eq!(shift(&d, &[(0, 9, None)], &c).err(), Some(Refused::OtherFile));
    assert_eq!(shift(&d, &[(3, 0, None)], &c).err(), Some(Refused::OtherFile));
    assert_eq!(shift(&d, &[(0, 0, None), (0, 0, None)], &c).err(), Some(Refused::OtherFile));
    assert_eq!(shift(&d, &[], &c).err(), Some(Refused::Unchanged));
    // too small to be seen, and content that is no content
    assert!(found(&open(table(&objects("q 1 0 0 1 40 400 cm /Im Do Q q 0 0 0 0 0 0 cm /Im Do Q Q Q /Im Do", "")))).is_empty());
}
