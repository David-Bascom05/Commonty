//! A copy that takes less room: its photos come down, everything else is as it was
mod support;
use commonty_pdf::{Cancel, Document, Object};
use commonty_pdf_edit::{lighter, Detail, Refused};
use std::process::Command;
use support::open;

const W: usize = 1600;
const H: usize = 1200;

// something like a photo: slow changes with a little noise
fn dots() -> Vec<u8> {
    let mut seed = 7u32;
    (0..W * H).flat_map(|i| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let (x, y, n) = ((i % W) as f64 / W as f64, (i / W) as f64 / H as f64, f64::from(seed >> 28));
        [(200.0 * x + n) as u8, (180.0 * y + 40.0 + n) as u8, (120.0 + 60.0 * (6.0 * x).sin() + n) as u8]
    }).collect()
}
fn jpeg(d: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 97).encode(d, W as u32, H as u32, image::ExtendedColorType::Rgb8).unwrap();
    out
}
fn file(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut at) = (b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec(), vec![]);
    for (i, (head, data)) in parts.iter().enumerate() {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).bytes());
        if data.is_empty() {
            out.extend(head.bytes());
        } else {
            out.extend(format!("<< {head} /Length {} >>\nstream\n", data.len()).bytes());
            out.extend(data);
            out.extend(b"\nendstream");
        }
        out.extend(b"\nendobj\n");
    }
    let (n, xref) = (parts.len() + 1, out.len());
    out.extend(format!("xref\n0 {n}\n0000000000 65535 f \n").bytes());
    at.iter().for_each(|a| out.extend(format!("{a:010} 00000 n \n").bytes()));
    out.extend(format!("trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes());
    out
}
// a page of 400 by 300 points with one picture over 360 by 270 of it, its text and what the picture's dictionary adds
fn with(extra: &str, data: Vec<u8>, mask: Vec<u8>) -> Vec<u8> {
    let content = b"q 360 0 0 270 20 20 cm /P Do Q BT /F 12 Tf 30 8 Td (As it was) Tj ET".to_vec();
    file(&[
        ("<< /Type /Catalog /Pages 2 0 R >>".into(), vec![]),
        ("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(), vec![]),
        ("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300] /Contents 4 0 R /Resources << /Font << /F 5 0 R >> /XObject << /P 6 0 R >> >> >>".into(), vec![]),
        (String::new(), content),
        ("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(), vec![]),
        (format!("/Type /XObject /Subtype /Image /Width {W} /Height {H} /BitsPerComponent 8 {extra}"), data),
        ("/Type /XObject /Subtype /Image /Width 1600 /Height 1200 /BitsPerComponent 8 /ColorSpace /DeviceGray".into(), mask),
    ])
}
fn photo() -> Vec<u8> {
    with("/ColorSpace /DeviceRGB /Filter /DCTDecode", jpeg(&dots()), vec![0; 4])
}
fn of(b: Vec<u8>, to: Detail) -> Result<Document, Refused> {
    lighter(&open(b), to, &Cancel::new()).map(|d| open(d.data().to_vec()))
}
fn picture(d: &Document) -> (i64, i64, String) {
    let page = d.pages(&Cancel::new()).unwrap().remove(0);
    let res = d.dict_get(&page.dict, "Resources").unwrap();
    let x = d.dict_get(res.as_dict().unwrap(), "XObject").unwrap();
    let p = d.dict_get(x.as_dict().unwrap(), "P").unwrap();
    let Object::Stream(s) = &*p else { panic!("no picture") };
    let int = |k: &str| d.dict_get(&s.dict, k).unwrap().as_i64().unwrap();
    (int("Width"), int("Height"), d.dict_get(&s.dict, "Filter").map_or(String::new(), |f| f.as_name().unwrap().as_str().unwrap().into()))
}
// how far the two pages are from each other on the mean, of 255
fn apart(a: &Document, b: &Document) -> f64 {
    let draw = |d: &Document| d.render_page(&d.pages(&Cancel::new()).unwrap()[0], 1.0, &Cancel::new()).unwrap().data;
    let (a, b) = (draw(a), draw(b));
    assert_eq!(a.len(), b.len());
    a.iter().zip(&b).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / a.len() as f64
}

#[test]
fn a_photo_comes_down_to_what_the_page_needs() {
    let (was, old) = (photo(), open(photo()));
    let good = of(was.clone(), Detail::Good).unwrap();
    let low = of(was.clone(), Detail::Low).unwrap();
    // 360 points are 5 inches: 750 dots of 150 to the inch, 480 of 96
    assert_eq!(picture(&good), (750, 563, "DCTDecode".into()));
    assert_eq!(picture(&low), (480, 360, "DCTDecode".into()));
    assert!(good.data().len() * 4 < was.len() && low.data().len() < good.data().len(), "{} {} {}", was.len(), good.data().len(), low.data().len());
    for d in [&good, &low] {
        let page = d.pages(&Cancel::new()).unwrap().remove(0);
        assert_eq!(d.page_text(&page, &Cancel::new()).unwrap().lines()[0].text, "As it was");
        let off = apart(&old, d);
        assert!(off < 3.0, "the page looks different by {off}");
    }
    // once is enough
    assert_eq!(of(good.data().to_vec(), Detail::Good).err(), Some(Refused::Unchanged));
}

#[test]
fn other_programs_read_it() {
    let at = std::env::temp_dir().join(format!("lighter-{}.pdf", std::process::id()));
    std::fs::write(&at, of(photo(), Detail::Good).unwrap().data()).unwrap();
    let run = |p: &str, a: &[&str]| {
        let o = Command::new(p).args(a).arg(&at).output().unwrap_or_else(|e| panic!("{p}: {e}"));
        assert!(o.status.success(), "{p}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    run("qpdf", &["--check"]);
    let list = run("pdfimages", &["-list"]);
    assert!(list.contains("750") && list.contains("jpeg"), "{list}");
    std::fs::remove_file(at).unwrap();
}

#[test]
fn a_whole_picture_becomes_a_photo_and_its_mask_stays() {
    let mask: Vec<u8> = (0..W * H).map(|i| if i % W < W / 2 { 255 } else { 0 }).collect();
    let was = with("/ColorSpace /DeviceRGB /SMask 7 0 R", dots(), mask);
    let new = of(was.clone(), Detail::Good).unwrap();
    assert_eq!(picture(&new).0, 750);
    assert!(new.data().len() * 10 < was.len());
    let off = apart(&open(was), &new);
    assert!(off < 3.0, "the page looks different by {off}");
}

#[test]
fn what_is_not_surely_a_photo_keeps_its_dots() {
    // its numbers mean something else than colours, or it is a stencil or in inks
    for extra in ["/ColorSpace /DeviceRGB /Decode [1 0 1 0 1 0]", "/ColorSpace [/Indexed /DeviceRGB 255 7 0 R]", "/ColorSpace /DeviceRGB /Mask [0 9 0 9 0 9]"] {
        let was = with(extra, dots(), vec![9; 768]);
        // it is packed all the same
        match of(was.clone(), Detail::Low) {
            Ok(new) => {
                assert_eq!(picture(&new), (W as i64, H as i64, "FlateDecode".into()), "{extra}");
                assert_eq!(apart(&open(was), &new), 0.0, "{extra}");
            }
            Err(e) => assert_eq!(e, Refused::Unchanged, "{extra}"),
        }
    }
}
