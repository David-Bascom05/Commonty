//! A picture of the person's own put on a page
mod support;
use commonty_pdf::photo::{packed, raw};
use commonty_pdf::{Cancel, Document, Limits, Page};
use commonty_pdf_edit::{album, mark, marks, pictured, redact, save, Arrangement, Bounds, Change, Mark, Photo, Refused, Shape};
use std::sync::Arc;
use support::{objects, open, stream, swap};

const RED: [u8; 3] = [230, 20, 20];

// 40 by 24 dots, blue but for a red quarter at the left top
fn dots() -> Vec<u8> {
    (0..24 * 40).flat_map(|i| if i % 40 < 20 && i / 40 < 12 { RED } else { [20, 20, 200] }).collect()
}
// as a camera writes it: how it was held, where it was, and a film after its end
fn jpeg(turn: u8, little: bool) -> Vec<u8> {
    let mut plain = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut plain, 95).encode(&dots(), 40, 24, image::ExtendedColorType::Rgb8).unwrap();
    let mut exif = b"Exif\0\0".to_vec();
    exif.extend(if little { [b"II".as_slice(), &[42, 0, 8, 0, 0, 0, 1, 0, 0x12, 1, 3, 0, 1, 0, 0, 0, turn, 0, 0, 0]].concat() } else { [b"MM".as_slice(), &[0, 42, 0, 0, 0, 8, 0, 1, 1, 0x12, 0, 3, 0, 0, 0, 1, 0, turn, 0, 0]].concat() });
    exif.extend(b"WHERE IT WAS");
    let long = (exif.len() as u16 + 2).to_be_bytes();
    [&plain[..2], &[0xff, 0xe1], &long, &exif, &[0xff, 0xff, 0xfe, 0, 9], b"REMARKS", &plain[2..], b"A FILM AFTER IT"].concat()
}
// the parts of a PNG, of dots `colors` bytes each
fn png(data: &[u8], w: u32, h: u32, kind: u8, colors: usize) -> Vec<u8> {
    let rows: Vec<u8> = data.chunks(w as usize * colors).flat_map(|r| [&[0], r].concat()).collect();
    let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    std::io::Write::write_all(&mut z, &rows).unwrap();
    let part = |name: &[u8], data: &[u8]| {
        let body = [name, data].concat();
        let crc = body.iter().fold(!0u32, |c, b| (0..8).fold(c ^ u32::from(*b), |c, _| if c & 1 == 1 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 }));
        [&(data.len() as u32).to_be_bytes(), &body[..], &(!crc).to_be_bytes()].concat()
    };
    let head = [&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, kind, 0, 0, 0]].concat();
    [b"\x89PNG\r\n\x1a\n".to_vec(), part(b"IHDR", &head), part(b"tEXt", b"Comment\0WHERE IT WAS"), part(b"IDAT", &z.finish().unwrap()), part(b"IEND", b"")].concat()
}

fn read(file: &[u8]) -> Arc<Photo> {
    Arc::new(Photo::read(file, &Cancel::new()).unwrap())
}
fn at(b: Bounds, photo: Option<Arc<Photo>>) -> Mark {
    Mark { color: [0; 3], shape: Shape::Picture { from: [b[0], b[1]], to: [b[2], b[3]], photo }, text: String::new() }
}
fn change(d: &Document, c: Change) -> Result<Document, Refused> {
    mark(d, &[(0, c)], &Cancel::new()).map(|d| open(d.data().to_vec()))
}
fn first(d: &Document) -> Page {
    d.pages(&Cancel::new()).unwrap().remove(0)
}
fn turned(turn: i32) -> Document {
    let mut a = Arrangement::of(2);
    a.rotate(0, turn);
    let d = open(stream(&objects(2)));
    if turn > 0 { save(&d, &a, &Cancel::new()).unwrap() } else { d }
}
fn says(d: &Document, what: &str) -> bool {
    d.data().windows(what.len()).any(|w| w == what.as_bytes())
}
// where among `w` dots a row there are red ones
fn red(data: &[u8], w: usize, n: usize) -> Option<Bounds> {
    let there = data.chunks_exact(n).enumerate().filter(|(_, p)| p[0] > 150 && p[1] < 90 && p[2] < 90).map(|(i, _)| ((i % w) as f64, (i / w) as f64));
    there.map(|(x, y)| [x, y, x + 1.0, y + 1.0]).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
}
// the same of the first page, in its points, as this library and as poppler draw it
fn drawn(d: &Document) -> Vec<Bounds> {
    let ours = d.render_page(&first(d), 2.0, &Cancel::new()).unwrap();
    let mut all = vec![red(&ours.data, ours.width, 4)];
    if std::process::Command::new("pdftoppm").arg("-v").output().is_ok() {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("picture-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.pdf"), d.data()).unwrap();
        assert!(std::process::Command::new("pdftoppm").args(["-r", "144", "-f", "1", "-l", "1", "-singlefile"]).args([dir.join("a.pdf"), dir.join("a")]).status().unwrap().success());
        let raw = std::fs::read(dir.join("a.ppm")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        all.push(red(&raw[raw.len() - ours.width * ours.height * 3..], ours.width, 3));
    } else {
        assert!(std::env::var_os("COMMONTY_PDF_TOOLS").is_none(), "pdftoppm is not installed");
    }
    all.into_iter().map(|b| b.expect("something red").map(|v| v / 2.0)).collect()
}
fn about(got: &[Bounds], want: Bounds, what: &str) {
    for (g, w) in got.iter().flat_map(|g| g.iter().zip(want)) {
        assert!((g - w).abs() <= 2.0, "{what}: {got:?}, not {want:?}");
    }
}

// where a quarter at the left top is, once a picture held so is seen upright: from the left, from the top
const QUARTERS: [(f64, f64); 8] = [(0.0, 0.0), (0.5, 0.0), (0.5, 0.5), (0.0, 0.5), (0.0, 0.0), (0.5, 0.0), (0.5, 0.5), (0.0, 0.5)];

#[test]
fn a_photo_is_upright_however_the_camera_was_held_and_the_page_is_turned() {
    for (turn, (x, y)) in (1u8..).zip(QUARTERS) {
        let p = read(&jpeg(turn, turn % 2 == 0));
        assert_eq!(p.size(), if turn >= 5 { (24, 40) } else { (40, 24) });
        // for the window
        let seen = raw(p.seen(), 1 << 20).unwrap();
        assert_eq!((seen.width, seen.height), p.size());
        let (w, h) = (seen.width as f64, seen.height as f64);
        about(&[red(&seen.data, seen.width, 3).unwrap()], [x * w, y * h, (x + 0.5) * w, (y + 0.5) * h], &format!("held {turn}, in the window"));
        for page in 0..4 {
            let (wide, high) = (w * 2.0, h * 2.0);
            let new = change(&turned(page), Change::On(at([30.0, 40.0, 30.0 + wide, 40.0 + high], Some(p.clone())))).unwrap();
            let want = [30.0 + x * wide, 40.0 + y * high, 30.0 + (x + 0.5) * wide, 40.0 + (y + 0.5) * high];
            about(&drawn(&new), want, &format!("held {turn}, page {page}"));
            let there = marks(&new, &first(&new));
            assert_eq!(there.len(), 1);
            assert_eq!(there[0].mark, at([30.0, 40.0, 30.0 + wide, 40.0 + high], None));
            let shown = pictured(&new, &first(&new), 0, &Cancel::new()).unwrap();
            let shown = raw(&shown, 1 << 20).unwrap();
            assert_eq!((shown.width, shown.height), p.size());
            about(&[red(&shown.data, shown.width, 3).unwrap()], [x * w, y * h, (x + 0.5) * w, (y + 0.5) * h], "the mark's own");
        }
    }
}

#[test]
fn what_a_camera_wrote_beside_a_photo_stays_out_of_the_file() {
    for file in [jpeg(1, true), png(&dots(), 40, 24, 2, 3)] {
        let p = read(&file);
        assert!(p.weight() < file.len(), "{} of {}", p.weight(), file.len());
        let new = change(&turned(0), Change::On(at([30.0, 40.0, 110.0, 88.0], Some(p)))).unwrap();
        for what in ["WHERE IT WAS", "Exif", "REMARKS", "A FILM"] {
            assert!(!says(&new, what), "{what}");
        }
        about(&drawn(&new), [30.0, 40.0, 70.0, 64.0], "drawn");
    }
}

#[test]
fn what_is_clear_in_a_picture_shows_the_page_and_grey_stays_grey() {
    // the left half red, the right half clear
    let dots: Vec<u8> = (0..400).flat_map(|i| [RED[0], RED[1], RED[2], if i % 20 < 10 { 255 } else { 0 }]).collect();
    let new = change(&turned(0), Change::On(at([30.0, 40.0, 110.0, 120.0], Some(read(&png(&dots, 20, 20, 6, 4)))))).unwrap();
    about(&drawn(&new), [30.0, 40.0, 70.0, 120.0], "half of it");
    let grey = read(&png(&[7; 400], 20, 20, 0, 1));
    let new = change(&turned(0), Change::On(at([30.0, 40.0, 110.0, 120.0], Some(grey)))).unwrap();
    assert!(says(&new, "/DeviceGray") && !says(&new, "/DeviceRGB"));
}

#[test]
fn a_picture_is_moved_without_a_second_one_and_goes_from_the_file_when_it_is_taken_off() {
    // dots that do not pack, to be found again
    let noise: Vec<u8> = (0..2700u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    let one = change(&turned(0), Change::On(at([30.0, 40.0, 60.0, 70.0], Some(read(&png(&noise, 30, 30, 2, 3)))))).unwrap();
    let mut said = at([50.0, 60.0, 110.0, 120.0], None);
    said.text = "Our house".into();
    let two = change(&one, Change::To(0, said.clone())).unwrap();
    assert_eq!(marks(&two, &first(&two))[0].mark, said);
    assert!(two.data().len() < one.data().len() + 1200, "{} after {}", two.data().len(), one.data().len());
    assert!(pictured(&two, &first(&two), 0, &Cancel::new()) == pictured(&one, &first(&one), 0, &Cancel::new()));
    let packed = packed(&noise, 30, 30, 3).unwrap();
    let holds = |d: &Document| d.data().windows(64).any(|w| w == &packed[100..164]);
    assert!(holds(&two));
    let none = mark(&one, &[(0, Change::Off(0))], &Cancel::new()).unwrap();
    assert!(marks(&none, &first(&none)).is_empty() && !holds(&none), "it is still in the file");
    // one of the file, where there is none
    assert_eq!(change(&turned(0), Change::On(at([30.0, 40.0, 60.0, 70.0], None))).err(), Some(Refused::OtherFile));
}

#[test]
fn a_picture_under_a_redaction_is_gone() {
    let one = change(&turned(0), Change::On(at([30.0, 40.0, 110.0, 88.0], Some(read(&jpeg(1, true)))))).unwrap();
    let new = redact(&one, &[(0, vec![[28.0, 38.0, 72.0, 66.0]])], &Cancel::new()).unwrap().doc;
    let page = first(&new);
    let bitmap = new.render_page(&page, 2.0, &Cancel::new()).unwrap();
    assert_eq!(red(&bitmap.data, bitmap.width, 4), None);
    // the rest of it is there: blue
    assert!(bitmap.data.chunks_exact(4).any(|p| p[2] > 150 && p[0] < 90));
}

#[test]
fn what_is_no_picture_is_refused_and_nothing_panics() {
    let (jpg, png) = (jpeg(6, true), png(&dots(), 40, 24, 2, 3));
    for file in [&jpg, &png] {
        for end in 0..file.len() {
            let _ = Photo::read(&file[..end], &Cancel::new());
        }
        for i in 0..file.len() {
            let mut bad = file.clone();
            bad[i] ^= 0xff;
            let _ = Photo::read(&bad, &Cancel::new());
        }
    }
    let ink = { let mut f = jpg.clone(); let at = f.windows(2).position(|w| w == [0xff, 0xc0]).unwrap(); f[at + 9] = 4; f };
    // as large as it says, which nothing is made for
    let vast = { let mut f = png.clone(); f[16..24].fill(0x7f); f };
    for bad in [&b"GIF89a"[..], b"", b"\xff\xd8", b"\xff\xd8\xff\xd9", &ink, &vast] {
        assert!(matches!(Photo::read(bad, &Cancel::new()), Err(Refused::Cannot(_))));
    }
    let p = read(&jpg);
    for (b, why) in [([30.0, 40.0, 31.0, 90.0], Refused::OffPage), ([-90.0, 0.0, -10.0, 50.0], Refused::OffPage), ([f64::NAN, 0.0, 10.0, 50.0], Refused::TooMuch), ([0.0, 0.0, 1e9, 50.0], Refused::TooMuch)] {
        assert_eq!(change(&turned(0), Change::On(at(b, Some(p.clone())))).err(), Some(why), "{b:?}");
    }
}

#[test]
fn a_look_that_is_not_ours_stays_in_the_picture_of_the_page() {
    let one = change(&turned(0), Change::On(at([30.0, 40.0, 110.0, 88.0], Some(read(&jpeg(1, true)))))).unwrap();
    for (from, to) in [("/Im Do Q\n", "/Im Do  \n"), ("/Subtype /Image", "/Subtype /Imago"), ("CommontyPicture", "CommontyPictura"), ("/BBox [0.0 ", "/BBox [9.0 ")] {
        let other = Document::open(swap(one.data(), from, to), Limits::default(), &Cancel::new()).unwrap();
        assert!(marks(&other, &first(&other)).is_empty(), "{from}");
        assert!(pictured(&other, &first(&other), 0, &Cancel::new()).is_err() || from.starts_with("Commonty"), "{from}");
    }
}

#[test]
fn pictures_become_a_pdf_a_page_each() {
    let c = Cancel::new();
    let see = [230u8, 20, 20, 128].repeat(6 * 40);
    let all = [jpeg(1, true), jpeg(6, false), png(&dots(), 40, 24, 2, 3), png(&see, 6, 40, 6, 4)].map(|f| Photo::read(&f, &c).unwrap());
    let d = open(album(&all, &c).unwrap().data().to_vec());
    let pages = d.pages(&c).unwrap();
    // each as its picture is seen: the second was held on its side
    let sizes: Vec<(i64, i64)> = pages.iter().map(|p| (p.size().0.round() as i64, p.size().1.round() as i64)).collect();
    assert_eq!(sizes, [(842, 505), (505, 842), (842, 505), (126, 842)]);
    let dot = |n: usize, x: f64, y: f64| {
        let m = d.render_page(&pages[n], 0.5, &c).unwrap();
        let at = ((y * m.height as f64) as usize * m.width + (x * m.width as f64) as usize) * 4;
        [m.data[at], m.data[at + 1], m.data[at + 2]]
    };
    let red = |p: [u8; 3]| p[0] > 180 && p[2] < 80;
    // the red quarter is at the left top, and at the right top once turned
    assert!(red(dot(0, 0.1, 0.1)) && !red(dot(0, 0.9, 0.9)) && red(dot(1, 0.9, 0.1)) && !red(dot(1, 0.1, 0.9)) && red(dot(2, 0.1, 0.1)));
    // what is half seen through lies on white
    assert!((130..=145).contains(&dot(3, 0.5, 0.5)[1]), "{:?}", dot(3, 0.5, 0.5));
    // nothing of what the camera wrote beside it, and another program draws it
    assert!(!d.data().windows(5).any(|w| w == b"WHERE"));
    let f = std::env::temp_dir().join(format!("commonty-album-{}.pdf", std::process::id()));
    std::fs::write(&f, d.data()).unwrap();
    let run = |p: &str, a: &str| std::process::Command::new(p).arg(a).arg(&f).output().unwrap();
    assert!(run("qpdf", "--check").status.success());
    let list = String::from_utf8(run("pdfimages", "-list").stdout).unwrap();
    std::fs::remove_file(&f).unwrap();
    assert_eq!(list.lines().filter(|l| l.contains(" rgb ")).count(), 4, "{list}");
    assert_eq!(album(&[], &c).err(), Some(Refused::TooMuch));
}
