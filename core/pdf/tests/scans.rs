//! Scans: fax coding, JBIG2 and JPEG 2000 read to the last sample (`support/scans.txt` says which
//! program wrote each), damaged ones without harm, and masks as scanners use them
mod support;
use commonty_pdf::image::{load, Picture};
use commonty_pdf::{Cancel, Document, Error, Limits};
use std::time::{Duration, Instant};

struct Scan {
    name: &'static str,
    w: usize,
    h: usize,
    // the filter and its settings
    how: &'static str,
    data: Vec<u8>,
    shared: Vec<u8>,
    gives: Vec<u8>,
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn scans() -> Vec<Scan> {
    include_str!("support/scans.txt").lines().filter(|l| !l.starts_with('#')).map(|l| {
        let f: Vec<&'static str> = l.split('|').collect();
        Scan { name: f[0], w: f[1].parse().unwrap(), h: f[2].parse().unwrap(), how: f[3], data: bytes(f[4]), shared: bytes(f[5]), gives: bytes(f[6]) }
    }).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect::<String>() + ">"
}

// the picture of `s` as object 5 of a file, which shows it over a yellow page; `more` is said of it as well
fn file(s: &Scan, more: &str, extra: &[(u32, String)]) -> Document {
    let (filter, parms) = s.how.split_once(' ').unwrap_or((s.how, ""));
    let colours = if filter == "/JPXDecode" || more.contains("/ImageMask") { "" } else { "/ColorSpace /DeviceGray" };
    let data = hex(&s.data);
    let shared = hex(&s.shared);
    let page = "1 1 0 rg 0 0 100 100 re f q 100 0 0 100 0 0 cm /Im Do Q";
    let globals = if filter == "/JBIG2Decode" { "/JBIG2Globals 6 0 R" } else { "" };
    let mut o: Vec<(u32, String)> = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
        (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /XObject << /Im 5 0 R >> >> >>".into()),
        (4, format!("<< /Length {} >>\nstream\n{page}\nendstream", page.len())),
        (5, format!("<< /Type /XObject /Subtype /Image /Width {} /Height {} {colours} /BitsPerComponent 1 /Filter [/ASCIIHexDecode {filter}] /DecodeParms [null << {parms} {globals} >>] {more} /Length {} >>\nstream\n{data}\nendstream", s.w, s.h, data.len())),
        (6, format!("<< /Filter /ASCIIHexDecode /Length {} >>\nstream\n{shared}\nendstream", shared.len())),
    ];
    o.extend(extra.iter().cloned());
    let refs: Vec<(u32, &str)> = o.iter().map(|(n, s)| (*n, s.as_str())).collect();
    Document::open(support::classic(&refs), Limits::default(), &Cancel::new()).unwrap()
}

fn picture(s: &Scan) -> Result<Option<Picture>, Error> {
    let d = file(s, "", &[]);
    let o = d.get(commonty_pdf::ObjId::new(5, 0)).unwrap();
    load(&d, &o, &Cancel::new().within(20_000), 0, None)
}

fn named(name: &str) -> Scan {
    scans().into_iter().find(|s| s.name == name).unwrap()
}

#[test]
fn every_scan_is_read_to_the_last_sample() {
    let all = scans();
    assert!(all.len() > 25);
    for s in all {
        let p = picture(&s).unwrap().unwrap_or_else(|| panic!("{}", s.name));
        assert_eq!((p.width, p.height, p.damaged), (s.w, s.h, false), "{}", s.name);
        let parts = s.gives.len() / (s.w * s.h);
        for (i, px) in p.rgba.chunks_exact(4).enumerate() {
            let (x, y) = (i % s.w, i / s.w);
            if s.how.starts_with("/JPX") {
                // where something was lost in packing, two readers may round it differently
                let most = if s.name == "jpx-lossy" { 1 } else { 0 };
                let same = (0..3).all(|k| px[k].abs_diff(s.gives[i * parts + k % parts]) <= most);
                assert!(same, "{} at {x}, {y}: {px:?}", s.name);
            } else {
                let mut dark = s.gives[y * s.w.div_ceil(8) + x / 8] >> (7 - x % 8) & 1 == 1;
                // these say that 1 is black in them, which in a PDF is then a light 1
                if s.name.starts_with("fax") {
                    dark = !dark;
                }
                assert_eq!(px[0] == 0, dark, "{} at {x}, {y}", s.name);
            }
        }
    }
}

#[test]
fn a_photo_shown_small_is_read_as_far_as_it_is_needed_and_looks_the_same() {
    let s = named("jpx-rgb");
    let d = file(&s, "", &[]);
    let o = d.get(commonty_pdf::ObjId::new(5, 0)).unwrap();
    let small = load(&d, &o, &Cancel::new(), 0, Some((5.0, 4.0))).unwrap().unwrap();
    let (p, whole) = (small, picture(&s).unwrap().unwrap());
    assert_eq!((p.width, p.height), (5, 4));
    let mean = |p: &Picture, k: usize| p.rgba.iter().skip(k).step_by(4).map(|v| f64::from(*v)).sum::<f64>() / (p.width * p.height) as f64;
    for k in 0..3 {
        assert!((mean(&p, k) - mean(&whole, k)).abs() < 6.0, "{} {}", mean(&p, k), mean(&whole, k));
    }
}

#[test]
fn a_scan_that_ends_early_shows_what_there_is_and_says_so() {
    for mut s in scans() {
        // the last bytes of the rarer ones can be all their mark at the end
        if !["fax-g4", "fax-2d", "jpx-rgb", "jpx-tiles"].contains(&s.name) {
            continue;
        }
        s.data.truncate(s.data.len() / 2);
        let p = picture(&s).unwrap().unwrap();
        assert!(p.damaged && (p.width, p.height) == (s.w, s.h), "{}", s.name);
    }
}

#[test]
fn damaged_scans_never_panic_and_never_run_on() {
    let mut x = 0x5ca9u64;
    let mut next = |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n as u64) as usize
    };
    let all = scans();
    let began = Instant::now();
    let mut read = 0;
    for round in 0..9000 {
        let s = &all[round % all.len()];
        let mut data = s.data.clone();
        for _ in 0..1 + next(4) {
            let i = next(data.len());
            data[i] = [next(256) as u8, 0, 0xff, data[i] ^ 1 << next(8)][next(4)];
        }
        if next(8) == 0 {
            data.truncate(next(data.len()));
        }
        let one = Instant::now();
        let s = Scan { data, shared: s.shared.clone(), gives: vec![], ..*s };
        read += usize::from(matches!(picture(&s), Ok(Some(_))));
        assert!(one.elapsed() < Duration::from_secs(10), "{} {}", s.name, hex(&s.data));
    }
    assert!(read > 1500, "{read}");
    assert!(began.elapsed() < Duration::from_secs(120));
}

#[test]
fn few_bytes_cannot_ask_for_much() {
    // a page of four thousand million samples, a thousand million symbols, and tiles of one sample
    let mut page = named("jbig2-words");
    page.data[11..19].copy_from_slice(&[0, 1, 0, 0, 0, 1, 0, 0]);
    assert!(matches!(picture(&page), Err(Error::Limit(_)) | Err(Error::Unsupported(_))), "{:?}", picture(&page).map(|_| ()));
    let mut tiles = named("jpx-gray");
    // the tile's own sides stand after the picture's
    tiles.data[24..32].copy_from_slice(&[0, 0, 0, 1, 0, 0, 0, 1]);
    let began = Instant::now();
    let _ = picture(&tiles);
    let mut big = named("jpx-gray");
    big.data[8..16].copy_from_slice(&[0, 1, 0, 0, 0, 1, 0, 0]);
    assert!(matches!(picture(&big), Err(Error::Limit(_))));
    let mut wide = named("fax-g4");
    wide.how = "/CCITTFaxDecode /K -1 /Columns 2000000000 /Rows 24";
    assert!(matches!(picture(&wide), Err(Error::Limit(_))));
    assert!(began.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_stop_is_heard() {
    for s in scans() {
        let d = file(&s, "", &[]);
        let c = Cancel::new();
        let o = d.get(commonty_pdf::ObjId::new(5, 0)).unwrap();
        c.stop();
        assert_eq!(load(&d, &o, &c, 0, None).err(), Some(Error::Cancelled), "{}", s.name);
    }
}

// words in a fine mask over one coarse colour: how many scanners write a page
#[test]
fn a_mask_lets_through_what_it_paints_as_finely_as_it_is() {
    let s = Scan { name: "", w: 1, h: 1, how: "/ASCIIHexDecode", data: b"FF>".to_vec(), shared: vec![], gives: vec![] };
    let mask = "<< /Type /XObject /Subtype /Image /Width 8 /Height 2 /ImageMask true /BitsPerComponent 1 /Filter /ASCIIHexDecode /Length 5 >>\nstream\nF0AA>\nendstream";
    let d = file(&s, "/Mask 7 0 R", &[(7, mask.into())]);
    let p = d.pages(&Cancel::new()).unwrap();
    let b = d.render_page(&p[0], 1.0, &Cancel::new()).unwrap();
    // above, the left half is masked out; below, every other eighth is
    let blue = |x: usize, y: usize| b.pixel(x, y)[2];
    assert!([(20, 20), (6, 80), (31, 80)].iter().all(|(x, y)| blue(*x, *y) < 20), "the page shows there");
    assert!([(80, 20), (19, 80), (44, 80)].iter().all(|(x, y)| blue(*x, *y) > 235), "the picture shows there");
}
