//! Redaction: what is under a box is out of the file, wherever it was, and the
//! rest stays. The saved file is read by other programs too (`others`)
mod support;
use commonty_pdf::{Cancel, Document, Limits, Object};
use commonty_pdf_edit::{mark, redact, Change, Mark, Redacted, Refused, Shape};
use std::io::Write;
use std::process::Command;
use support::{open, shown, stream, table};

const SECRET: &str = "SECRET";

fn streamed(dict: &str, data: &str) -> String {
    format!("<< {dict} /Length {} >>\nstream\n{data}\nendstream", data.len())
}

/// A small photo as a camera writes it: a comment and a place in its own file. As hex, as a
/// test's file is text
fn photo() -> String {
    let mut b = vec![];
    let px: Vec<u8> = (0..32 * 32).flat_map(|i| [(i % 32 * 8) as u8, (i / 32 * 8) as u8, 90]).collect();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut b, 90).encode(&px, 32, 32, image::ExtendedColorType::Rgb8).unwrap();
    let seg = |kind: u8, s: &[u8]| [&[0xff, kind][..], &(s.len() as u16 + 2).to_be_bytes(), s].concat();
    let own = [seg(0xe1, b"Exif\0\0SECRET place"), seg(0xfe, b"SECRET comment")].concat();
    [&b[..2], &own, &b[2..], b"SECRET after the end"].concat().iter().map(|b| format!("{b:02x}")).collect::<String>() + ">"
}

/// "SECRET" in every place a PDF can hold it, "KEEP" beside it where it can be seen
fn objects() -> Vec<(usize, String)> {
    let photo = photo();
    let picture = |extra: &str| streamed(&format!("/Type /XObject /Subtype /Image /Width 32 /Height 32 /BitsPerComponent 8 /ColorSpace /DeviceRGB /Filter [/ASCIIHexDecode /DCTDecode] {extra}"), &photo);
    let page = |contents: usize, more: &str| format!("<< /Type /Page /Parent 2 0 R /Contents {contents} 0 R {more} >>");
    let one = "BT /F1 12 Tf 40 300 Td (KEEP before ) Tj [(SEC) -20 (RET)] TJ ( KEEP after) Tj ET\n\
        BT /F1 12 Tf 40 280 Td (KEEP line) Tj 0 -20 Td (KEEP under) Tj ET\n\
        BT /F1 12 Tf 3 Tr 40 240 Td (SECRET unseen) Tj ET\n\
        1 1 1 rg BT 0 Tr /F1 12 Tf 110 302 Td (SECRET) Tj ET 0 g\n\
        /OC /Off BDC BT /F1 12 Tf 40 200 Td (SECRET layer) Tj ET EMC\n\
        /Span << /ActualText (SECRET spoken) >> BDC BT /F1 12 Tf 40 180 Td (KEEP shown) Tj ET EMC\n\
        /Note << /SECRET 1 >> DP\n\
        BT /F1 12 Tf 400 180 Td (SECRET off the page) Tj ET\n\
        q 60 0 0 60 40 100 cm /Im1 Do Q\n/Fm1 Do\n% SECRET remark\n";
    let o: Vec<String> = vec![
        /* 1 */ "<< /Type /Catalog /Pages 2 0 R /Outlines 14 0 R /AcroForm << /Fields [16 0 R] /XFA (SECRET xfa) >> /StructTreeRoot 17 0 R /Metadata 18 0 R /Names << /EmbeddedFiles << /Names [(SECRET.txt) 19 0 R] >> /JavaScript << /Names [(a) << /S /JavaScript /JS (SECRET script) >>] >> >> /OCProperties << /OCGs [21 0 R] /D << /OFF [21 0 R] >> >> /PieceInfo << /X << /Private (SECRET piece) >> >> >>".into(),
        /* 2 */ "<< /Type /Pages /Kids [5 0 R 6 0 R] /Count 2 /MediaBox [0 0 300 400] /Resources 7 0 R >>".into(),
        /* 3 */ "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        /* 4 */ "<< /Title (SECRET title) /Author (SECRET author) >>".into(),
        /* 5 */ page(8, "/Annots [10 0 R 11 0 R 12 0 R 13 0 R 16 0 R 23 0 R] /Thumb 24 0 R /Metadata 18 0 R /AA << /O << /S /JavaScript /JS (SECRET opened) >> >>"),
        /* 6 */ page(9, ""),
        /* 7 */ "<< /Font << /F1 3 0 R >> /XObject << /Im1 25 0 R /Fm1 22 0 R >> /Properties << /Off 21 0 R >> >>".into(),
        /* 8 */ streamed("", one),
        /* 9 */ streamed("", "BT /F1 12 Tf 40 300 Td (KEEP second) Tj ET q 60 0 0 60 40 100 cm /Im1 Do Q /Fm1 Do"),
        /* 10 */ "<< /Type /Annot /Subtype /Text /Rect [200 380 210 390] /Contents (SECRET note) >>".into(),
        /* 11 */ "<< /Type /Annot /Subtype /Link /Rect [40 296 200 312] /A << /S /URI /URI (https://example.org/SECRET) >> >>".into(),
        /* 12 */ "<< /Type /Annot /Subtype /Link /Rect [200 20 220 30] /A << /S /URI /URI (https://example.org/?who=SECRET) >> >>".into(),
        /* 13 */ "<< /Type /Annot /Subtype /Link /Rect [240 20 260 30] /A << /S /URI /URI (https://example.org/KEEP) >> >>".into(),
        /* 14 */ "<< /Type /Outlines /First 15 0 R /Last 15 0 R /Count 1 >>".into(),
        /* 15 */ "<< /Title (SECRET chapter) /Parent 14 0 R /Dest [5 0 R /Fit] >>".into(),
        /* 16 */ "<< /Type /Annot /Subtype /Widget /Rect [40 60 140 76] /FT /Tx /T (SECRET field) /V (SECRET typed) /DA (/F1 10 Tf 0 g) /AP << /N 26 0 R >> >>".into(),
        /* 17 */ "<< /Type /StructTreeRoot /K << /S /P /ActualText (SECRET tag) /Alt (SECRET alt) >> >>".into(),
        /* 18 */ streamed("/Type /Metadata /Subtype /XML", "<x>SECRET metadata</x>"),
        /* 19 */ "<< /Type /Filespec /F (SECRET.txt) /EF << /F 20 0 R >> >>".into(),
        /* 20 */ streamed("/Type /EmbeddedFile", "SECRET attached"),
        /* 21 */ "<< /Type /OCG /Name (SECRET layer name) >>".into(),
        /* 22 */ streamed("/Type /XObject /Subtype /Form /BBox [0 0 300 400] /PieceInfo << /Y (SECRET inner piece) >>", "BT /F1 12 Tf 40 340 Td (HEAD KEEP) Tj ET"),
        /* 23 */ "<< /Type /Annot /Subtype /FreeText /Rect [40 40 140 54] /Contents (SECRET free) /AP << /N 27 0 R >> >>".into(),
        /* 24 */ streamed("/Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray", "SECRET thumb"),
        /* 25 */ picture("/Metadata 18 0 R"),
        /* 26 */ streamed("/Type /XObject /Subtype /Form /BBox [0 0 100 16]", "BT /F1 10 Tf 2 4 Td (SECRET typed) Tj ET"),
        /* 27 */ streamed("/Type /XObject /Subtype /Form /BBox [0 0 100 14]", "BT /F1 10 Tf 2 4 Td (KEEP put) Tj ET"),
    ];
    o.into_iter().enumerate().map(|(i, b)| (i + 1, b)).collect()
}

/// A place of the page, from its bottom left, as the page is shown
fn at(b: [f64; 4]) -> [f64; 4] {
    [b[0], 400.0 - b[3], b[2], 400.0 - b[1]]
}

/// The word in the first line with what lies on it, the answer in the form, a corner of the photo
fn boxes() -> Vec<(usize, Vec<[f64; 4]>)> {
    let wide = |s: &str| {
        let d = open(table(&objects()));
        let c = Cancel::new();
        let page = &d.pages(&c).unwrap()[0];
        let g = d.page_text(page, &c).unwrap().glyphs;
        let i = (0..g.len()).find(|i| g[*i..].iter().map(|g| &g.text[..]).collect::<String>().starts_with(s)).unwrap();
        (g[i].x0, g[i + s.len() - 1].x1)
    };
    let (a, end) = wide(SECRET);
    vec![(0, vec![at([a, 296.0, end, 313.0]), at([38.0, 58.0, 142.0, 78.0]), at([40.0, 100.0, 60.0, 130.0])])]
}

fn all_of(d: &Document) -> String {
    let c = Cancel::new();
    let mut s = String::from_utf8_lossy(d.data()).into_owned();
    for l in d.located() {
        let o = d.get(l.id).unwrap();
        s += &told(&o);
        if let Object::Stream(_) = &*o {
            s += &String::from_utf8_lossy(&d.stream_data(&o, &c).unwrap_or_default());
        }
    }
    s
}
fn told(o: &Object) -> String {
    match o {
        Object::String(s) => format!("({})", String::from_utf8_lossy(&s.bytes)),
        Object::Name(n) => String::from_utf8_lossy(&n.0).into_owned(),
        Object::Array(a) => a.iter().map(told).collect(),
        o => o.as_dict().into_iter().flatten().map(|(k, v)| String::from_utf8_lossy(&k.0).into_owned() + &told(v)).collect(),
    }
}

fn done(f: &[u8], boxes: &[(usize, Vec<[f64; 4]>)]) -> Redacted {
    redact(&open(f.to_vec()), boxes, &Cancel::new()).unwrap()
}

/// What other programs find in a file: qpdf's plain rewriting of every object
/// and stream, and what poppler reads as text, attached files, metadata and pictures.
/// None where they are not installed, which `COMMONTY_PDF_TOOLS=1` (GitHub's runs, app.yml) does not allow
fn others(file: &[u8]) -> Option<String> {
    let dir = tempfile::tempdir().unwrap();
    let (at, pictures) = (dir.path().join("a.pdf"), dir.path().join("p"));
    std::fs::File::create(&at).unwrap().write_all(file).unwrap();
    let at = at.to_str().unwrap();
    let run = |program: &str, args: &[&str]| -> Option<Vec<u8>> {
        let out = match Command::new(program).args(args).output() {
            Ok(out) => out,
            Err(e) => {
                assert!(std::env::var_os("COMMONTY_PDF_TOOLS").is_none(), "{program}: {e}");
                return None;
            }
        };
        assert!(out.status.success(), "{program}: {}", String::from_utf8_lossy(&out.stderr));
        Some(out.stdout)
    };
    run("qpdf", &["--check", at])?;
    let mut all = run("qpdf", &["--qdf", "--object-streams=disable", "--decode-level=generalized", at, "-"])?;
    for (program, args) in [("pdftotext", &["-raw", at, "-"][..]), ("pdftotext", &["-layout", "-nopgbrk", at, "-"]), ("pdfinfo", &[at]), ("pdfinfo", &["-meta", at]), ("pdfinfo", &["-js", at]), ("pdfinfo", &["-url", at]), ("pdfdetach", &["-list", at])] {
        all.extend(run(program, args)?);
    }
    run("pdfimages", &["-all", at, pictures.to_str().unwrap()])?;
    for f in std::fs::read_dir(dir.path()).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_none_or(|e| e != "pdf")) {
        all.extend(std::fs::read(f).unwrap());
    }
    Some(String::from_utf8_lossy(&all).into_owned())
}

#[test]
fn what_is_under_a_box_is_nowhere_in_the_file() {
    for (packed, f) in [(false, table(&objects())), (true, stream(&objects()))] {
        // the same, with an earlier version of the page in the file as well
        let mut twice = f.clone();
        if !packed {
            let mut before = objects();
            before[7].1 = streamed("", "BT /F1 12 Tf 40 300 Td (SECRET draft) Tj ET");
            twice = table(&before);
            let (at, xref) = (twice.len(), open(twice.clone()).revisions().last().unwrap().startxref);
            twice.extend(format!("8 0 obj\n{}\nendobj\n", objects()[7].1).bytes());
            let table = twice.len();
            twice.extend(format!("xref\n8 1\n{at:010} 00000 n \ntrailer\n<< /Size 28 /Root 1 0 R /Info 4 0 R /Prev {xref} >>\nstartxref\n{table}\n%%EOF\n").bytes());
            assert_eq!(open(twice.clone()).revisions().len(), 2);
        }
        assert!(all_of(&open(twice.clone())).contains(SECRET));
        for f in [f, twice] {
            let was = open(f.clone());
            let new = redact(&was, &boxes(), &Cancel::new()).unwrap();
            // the original is as it was
            assert_eq!(was.data(), f);
            let all = all_of(&new.doc);
            assert!(!all.contains(SECRET), "{all}");
            assert_eq!(new.left, []);
            for part in ["Outlines", "AcroForm", "Metadata", "Names", "StructTreeRoot", "Info", "Widget", "JavaScript", "OCProperties", "PieceInfo", "Prev", "ActualText", "Exif"] {
                assert!(!all.contains(part), "{part}: {all}");
            }
            let says = shown(&new.doc);
            for k in ["KEEP before", "KEEP after", "KEEP line", "KEEP under", "KEEP shown", "HEAD KEEP", "KEEP put"] {
                assert!(says[0].0.contains(k), "{k}: {says:?}");
            }
            assert_eq!(says[1], shown(&was)[1]);
            assert!(all.contains("https://example.org/KEEP"));
            if let Some(all) = others(new.doc.data()) {
                assert!(!all.contains(SECRET), "{all}");
                assert!(all.contains("KEEP before") && all.contains("KEEP second") && all.contains("0 embedded files"), "{all}");
            }
        }
    }
    // the other programs do find it where it is
    if let Some(all) = others(&table(&objects())) {
        assert!(all.matches(SECRET).count() > 20, "{all}");
    }
}

#[test]
fn a_photo_loses_what_is_under_the_box_and_keeps_the_rest() {
    let new = done(&table(&objects()), &boxes());
    let (c, was) = (Cancel::new(), open(table(&objects())));
    let picture = |d: &Document, page: usize| {
        let p = &d.pages(&c).unwrap()[page];
        let res = d.dict_get(&p.dict, "Resources").unwrap();
        let all = d.dict_get(res.as_dict().unwrap(), "XObject").unwrap();
        let o = all.as_dict().unwrap().values().map(|o| d.resolve(o)).find(|o| o.as_dict().is_some_and(|x| x.contains_key(&commonty_pdf::Name::new("Width")))).unwrap();
        commonty_pdf::image::load(d, &o, &c, 1, None).unwrap().unwrap()
    };
    let (a, b, other) = (picture(&was, 0), picture(&new.doc, 0), picture(&new.doc, 1));
    let px = |p: &commonty_pdf::image::Picture, x: usize, y: usize| p.rgba[(y * p.width + x) * 4..][..3].to_vec();
    // 60 points wide and 32 samples: the box covers a third of its width and half its height
    for (x, y) in [(0, 31), (8, 20), (5, 17)] {
        assert!(px(&a, x, y).iter().any(|v| *v > 40) && px(&b, x, y).iter().all(|v| *v < 25), "{x} {y}: {:?}", px(&b, x, y));
    }
    for (x, y) in [(20, 25), (25, 3), (3, 3)] {
        assert!(px(&a, x, y).iter().zip(px(&b, x, y)).all(|(a, b)| a.abs_diff(b) < 25), "{x} {y}");
    }
    // the same photo on the other page has no box on it
    assert_eq!(px(&other, 5, 25), px(&a, 5, 25));
}

#[test]
fn no_step_tells_how_wide_a_letter_was() {
    let new = done(&table(&objects()), &boxes());
    let c = Cancel::new();
    let page = &new.doc.pages(&c).unwrap()[0];
    let said = String::from_utf8(new.doc.page_content(page, &c).unwrap()).unwrap();
    let line = &said[..said.find("ET").unwrap()];
    // each run at a place of its own, and no word step or letter code between
    assert_eq!((line.matches("Tm").count(), line.matches("TJ").count()), (2, 2), "{line}");
    assert!(!line.contains("-20") && !line.contains("Td"), "{line}");
}

#[test]
fn a_word_that_stands_elsewhere_too_is_told() {
    let mut o = objects();
    o[8].1 = streamed("", "BT /F1 12 Tf 40 300 Td (To secret again) Tj ET");
    let new = done(&table(&o), &boxes());
    assert_eq!(new.left, [(SECRET.to_string(), vec![1])]);
}

#[test]
fn turned_pages_and_boxes_drawn_from_any_corner() {
    let mut o = objects();
    o[4].1 = o[4].1.replace("/Contents", "/Rotate 90 /Contents");
    let f = table(&o);
    let d = open(f.clone());
    let c = Cancel::new();
    let p = &d.pages(&c).unwrap()[0];
    let on: Vec<[f64; 4]> = boxes()[0].1.iter().map(|b| {
        let (x, y) = (p.to_view(b[0], 400.0 - b[1]), p.to_view(b[2], 400.0 - b[3]));
        [y.0, x.1, x.0, y.1]
    }).collect();
    assert!(!all_of(&done(&f, &[(0, on)]).doc).contains(SECRET));
}

#[test]
fn words_that_run_up_the_page_go_and_those_beside_them_stay() {
    let mut o = objects();
    o[4].1 = "<< /Type /Page /Parent 2 0 R /Contents 8 0 R >>".into();
    o[7].1 = streamed("", "BT /F1 12 Tf 0 1 -1 0 100 50 Tm (KEEP ) Tj (SECRET) Tj ( KEEP) Tj ET BT /F1 12 Tf 0 1 -1 0 120 50 Tm (KEEP other line) Tj ET");
    // by the letters' widths "KEEP " is 35.4 long, and SECRET 48.7 after it
    let new = done(&table(&o), &[(0, vec![at([85.0, 84.0, 105.0, 135.0])])]);
    let (all, says) = (all_of(&new.doc), &shown(&new.doc)[0].0);
    assert!(!all.contains(SECRET) && all.contains("(KEEP other line)"), "{all}");
    // read sideways its letters come in another order: none of SECRET, all of the others
    let count = |c: char| says.matches(c).count();
    assert_eq!((count('S') + count('C') + count('R') + count('T'), count('K'), count('P')), (0, 3, 3), "{says}");
}

#[test]
fn marks_put_on_here_stay_on_the_page_as_they_look() {
    let shapes = [
        ("highlight", Shape::Highlight(vec![at([38.0, 296.0, 110.0, 312.0])])),
        ("underline", Shape::Line { boxes: vec![at([38.0, 296.0, 110.0, 312.0])], through: false }),
        ("strike", Shape::Line { boxes: vec![at([38.0, 296.0, 110.0, 312.0])], through: true }),
        ("note", Shape::Note([200.0, 200.0])),
        ("draw", Shape::Draw { lines: vec![vec![[150.0, 200.0], [220.0, 240.0], [260.0, 200.0]]], width: 2.0 }),
        ("text", Shape::Text { at: [150.0, 250.0], size: 12.0, wide: 90.0 }),
    ];
    for (kind, shape) in shapes {
        let text = if kind == "text" { "KEEP mine" } else if kind == "draw" { "" } else { "SECRET remark" };
        let on = Mark { color: [200, 30, 30], shape, text: text.into() };
        let d = mark(&open(table(&objects())), &[(0, Change::On(on))], &Cancel::new()).unwrap();
        let new = redact(&d, &boxes(), &Cancel::new()).unwrap_or_else(|e| panic!("{kind}: {e:?}"));
        assert!(!all_of(&new.doc).contains(SECRET), "{kind}");
        assert_eq!(shown(&new.doc)[0].0.contains("KEEP mine"), kind == "text");
        // and with nothing covered on their page
        let new = redact(&d, &[(1, vec![at([38.0, 296.0, 110.0, 312.0])])], &Cancel::new()).unwrap_or_else(|e| panic!("{kind}, on another page: {e:?}"));
        assert!(!all_of(&new.doc).contains("remark"), "{kind}");
    }
}

#[test]
fn what_cannot_be_taken_out_for_sure_is_refused() {
    let no = |o: &[(usize, String)], b: &[(usize, Vec<[f64; 4]>)]| redact(&open(table(o)), b, &Cancel::new()).err();
    let o = objects();
    assert_eq!(no(&o, &[]), Some(Refused::Unchanged));
    assert_eq!(no(&o, &[(7, vec![[0.0, 0.0, 9.0, 9.0]])]), Some(Refused::OtherFile));
    assert_eq!(no(&o, &[(0, vec![[900.0, 0.0, 950.0, 9.0]])]), Some(Refused::OffPage));
    assert_eq!(no(&o, &[(0, vec![[f64::NAN, 0.0, 950.0, 9.0]])]), Some(Refused::TooMuch));
    // a font whose letters are where nobody here knows
    let mut far = o.clone();
    far[2].1 = "<< /Type /Font /Subtype /Type0 /BaseFont /Odd /Encoding /UniJIS-UTF16-V /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Odd >>] >>".into();
    assert!(matches!(no(&far, &boxes()), Some(Refused::CannotOn(0, _))), "{:?}", no(&far, &boxes()));
    // a scan that cannot be read whole
    let mut fax = o.clone();
    fax[24].1 = streamed("/Type /XObject /Subtype /Image /Width 32 /Height 32 /BitsPerComponent 1 /ColorSpace /DeviceGray /Filter /CCITTFaxDecode", "0000");
    assert!(matches!(no(&fax, &boxes()), Some(Refused::CannotOn(0, _))));
    // stopped
    let c = Cancel::new();
    c.stop();
    assert!(redact(&open(table(&o)), &boxes(), &c).is_err());
}

#[test]
fn a_scan_of_any_kind_loses_what_is_under_the_box_and_nothing_else() {
    let c = Cancel::new();
    let scans = include_str!("../../tests/support/scans.txt").lines().filter(|l| !l.starts_with('#'));
    let mut seen = 0;
    for f in scans.map(|l| l.split('|').collect::<Vec<_>>()) {
        let (w, h): (usize, usize) = (f[1].parse().unwrap(), f[2].parse().unwrap());
        let (filter, parms) = f[3].split_once(' ').unwrap_or((f[3], ""));
        let colours = if filter == "/JPXDecode" { "" } else { "/ColorSpace /DeviceGray" };
        let globals = if f[5].is_empty() { "" } else { "/JBIG2Globals 25 0 R" };
        let mut o = objects();
        o[7].1 = streamed("", "q 200 0 0 300 50 50 cm /Im1 Do Q");
        o[8].1 = o[7].1.clone();
        o[4].1 = "<< /Type /Page /Parent 2 0 R /Contents 8 0 R >>".into();
        // the shapes one scan leans on may be the other's as well
        o[23].1 = streamed("/Filter /ASCIIHexDecode", &format!("{}>", f[5]));
        o[23].0 = 25;
        o[24].1 = streamed(&format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} {colours} /BitsPerComponent 1 /Filter [/ASCIIHexDecode {filter}] /DecodeParms [null << {parms} {globals} >>]"), &format!("{}>", f[4]));
        o[24].0 = 24;
        o[6].1 = "<< /XObject << /Im1 24 0 R >> >>".into();
        o.swap(23, 24);
        // the left half of the first page's
        let new = done(&table(&o), &[(0, vec![at([40.0, 40.0, 150.0, 360.0])])]).doc;
        let picture = |d: &Document, page: usize| {
            let p = &d.pages(&c).unwrap()[page];
            let res = d.dict_get(&p.dict, "Resources").unwrap();
            let all = d.dict_get(res.as_dict().unwrap(), "XObject").unwrap();
            let o = d.resolve(all.as_dict().unwrap().values().next().unwrap());
            commonty_pdf::image::load(d, &o, &c, 1, None).unwrap().unwrap()
        };
        let (was, a, b) = (picture(&open(table(&o)), 0), picture(&new, 0), picture(&new, 1));
        assert_eq!((a.width, a.height), (w, h), "{}", f[0]);
        // what JPEG makes of a photo is a shade off
        let shade = if filter == "/JPXDecode" { 70 } else { 0 };
        for (i, ((was, a), b)) in was.rgba.chunks_exact(4).zip(a.rgba.chunks_exact(4)).zip(b.rgba.chunks_exact(4)).enumerate() {
            let near = |a: &[u8]| (0..3).all(|k| a[k].abs_diff(was[k]) <= shade);
            match (i % w) as f64 + 0.5 - w as f64 / 2.0 {
                x if x < -1.0 => assert!(a[..3].iter().all(|v| *v <= shade), "{} {i}: {a:?}", f[0]),
                x if x > 1.0 => assert!(near(a), "{} {i}: {a:?} {was:?}", f[0]),
                _ => {}
            }
            assert_eq!(was, b, "{} {i}", f[0]);
        }
        let raw = |what: &[u8]| new.data().windows(what.len()).any(|w| w == what);
        assert!(!raw(b"JBIG2") && !raw(b"CCITT") && !raw(b"OpenJPEG"), "{}", f[0]);
        seen += 1;
    }
    assert!(seen > 25);
}

#[test]
fn a_scan_keeps_the_words_under_it_outside_the_boxes() {
    let mut o = objects();
    o[7].1 = streamed("", "q 300 0 0 400 0 0 cm /Im1 Do Q BT 3 Tr /F1 12 Tf 40 300 Td (KEEP before ) Tj (SECRET) Tj ( KEEP after) Tj ET");
    let new = done(&table(&o), &boxes()[..1].iter().map(|(p, b)| (*p, b[..2].to_vec())).collect::<Vec<_>>());
    let says = &shown(&new.doc)[0].0;
    assert!(says.contains("KEEP before") && says.contains("KEEP after") && !all_of(&new.doc).contains(SECRET), "{says}");
}

#[test]
fn a_file_changed_anywhere_never_keeps_a_word_under_a_box() {
    let mut x = 0x5eedu64;
    let mut next = |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n as u64) as usize
    };
    let b = boxes();
    let (mut made, base) = (0, [table(&objects()), stream(&objects())]);
    for round in 0..600 {
        let mut f = base[round % 2].clone();
        for _ in 0..1 + next(3) {
            let at = next(f.len());
            f[at] = b"0123 <>[]/()R\xff"[next(14)];
        }
        let Ok(d) = Document::open(f, Limits::default(), &Cancel::new()) else { continue };
        let Ok(new) = redact(&d, &b, &Cancel::new()) else { continue };
        made += 1;
        let c = Cancel::new();
        let page = &new.doc.pages(&c).unwrap()[0];
        for g in new.doc.page_text(page, &c).unwrap().glyphs {
            let (x, y) = page.to_view((g.x0 + g.x1) / 2.0, g.y + 0.3 * g.size);
            assert!(g.text.trim().is_empty() || !b[0].1.iter().any(|b| x > b[0] && x < b[2] && y > b[1] && y < b[3]), "round {round}: {g:?}");
        }
    }
    assert!(made > 150, "{made}");
}
