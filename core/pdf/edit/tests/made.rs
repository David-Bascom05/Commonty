//! Fields put on a page and taken off, and totals, as other programs read them too
mod support;
use commonty_pdf::{Cancel, Document, Name};
use commonty_pdf_edit::lines::Face;
use commonty_pdf_edit::{flat, Letters, fields, fill, has_sums, make, save, totals, Arrangement, Field, How, Kind, Made, Making, Of, Refused};
use support::{objects, open, shown, stream, table};

fn field(page: usize, name: &str, top: f64, kind: Making) -> Made {
    Made { page, bounds: [20.0, top, 140.0, top + 18.0], name: name.into(), required: false, kind, letters: None }
}
fn text() -> Making {
    Making::Text { lines: false }
}
fn on(d: &Document, page: usize) -> Vec<Field> {
    fields(d, &d.pages(&Cancel::new()).unwrap()[page])
}
fn made(d: &Document, on: &[Made], off: &[u32]) -> Result<Document, Refused> {
    Ok(open(make(d, on, off, &[], &Cancel::new())?.data().to_vec()))
}
fn of(d: &Document, name: &str) -> Field {
    (0..d.pages(&Cancel::new()).unwrap().len()).flat_map(|p| on(d, p)).find(|f| f.name == name).unwrap_or_else(|| panic!("no {name}"))
}
fn put(d: &Document, values: &[(&str, &str)]) -> Result<Document, Refused> {
    let values: Vec<(u32, String)> = values.iter().map(|(n, v)| (of(d, n).of, v.to_string())).collect();
    Ok(open(fill(d, &values, &Cancel::new())?.data().to_vec()))
}
fn bill() -> Vec<Made> {
    vec![
        field(0, "Rent", 20.0, text()),
        field(0, "Heat", 45.0, text()),
        field(1, "Total", 20.0, Making::Total(vec![Of::New(0), Of::New(1)])),
        field(1, "I have read it", 45.0, Making::Tick),
        field(1, "Paid by", 70.0, Making::Choice(vec!["Bank".into(), "Card".into()])),
        Made { required: true, ..field(2, "Remarks", 20.0, Making::Text { lines: true }) },
    ]
}
/// `args` with the file in place of `@`; none where the program is not installed
fn other(d: &Document, args: &[&str]) -> Option<String> {
    let file = std::env::temp_dir().join(format!("made-{}-{:?}.pdf", std::process::id(), std::thread::current().id()));
    std::fs::write(&file, d.data()).unwrap();
    let args: Vec<&str> = args.iter().map(|a| if *a == "@" { file.to_str().unwrap() } else { a }).collect();
    let out = std::process::Command::new(args[0]).args(&args[1..]).output();
    std::fs::remove_file(&file).unwrap();
    let Ok(out) = out else {
        assert!(std::env::var_os("COMMONTY_PDF_TOOLS").is_none(), "{} is not installed", args[0]);
        return None;
    };
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[test]
fn fields_put_on_a_page_are_there_and_can_be_filled_in() {
    for f in [table(&objects(3)), stream(&objects(3))] {
        for turn in 0..4 {
            let mut d = open(f.clone());
            if turn > 0 {
                let mut a = Arrangement::of(3);
                (0..3).for_each(|p| { a.rotate(p, turn); });
                d = save(&d, &a, &Cancel::new()).unwrap();
            }
            let new = made(&d, &bill(), &[]).unwrap();
            assert!(new.data().starts_with(d.data()));
            let there: Vec<(String, [i64; 4])> = (0..3).flat_map(|p| on(&new, p)).map(|f| (f.name, f.bounds.map(|v| v.round() as i64))).collect();
            assert_eq!(there, bill().iter().map(|m| (m.name.clone(), m.bounds.map(|v| v as i64))).collect::<Vec<_>>(), "turn {turn}");
            assert!(!has_sums(&new), "its total is one that is worked out here");
            assert_eq!((of(&new, "Remarks").required, &of(&new, "Remarks").kind), (true, &Kind::Text { lines: true, most: None, comb: false }));
            assert_eq!(of(&new, "Total").total.map(|t| (t.how, t.of)), Some((How::Sum, vec!["Rent".into(), "Heat".into()])));
            let full = put(&new, &[("Rent", "850,00"), ("Heat", "75,5"), ("I have read it", "Yes"), ("Paid by", "Card"), ("Remarks", "None")]).unwrap();
            assert_eq!(["Rent", "Total", "I have read it", "Paid by"].map(|n| of(&full, n).value), ["850,00", "925,50", "Yes", "Card"]);
            if let Some(says) = other(&full, &["pdftotext", "@", "-"]) {
                assert!(["850,00", "925,50", "Card", "None"].iter().all(|w| says.contains(w)), "turn {turn}: {says}");
            }
        }
    }
}

#[test]
fn a_total_follows_what_it_adds_up() {
    let d = made(&open(stream(&objects(3))), &bill(), &[]).unwrap();
    let at = |n: &str| of(&d, n).of;
    let now = |v: &[(u32, String)]| totals(&d, v, &Cancel::new()).unwrap();
    assert_eq!(now(&[]), []);
    assert_eq!(now(&[(at("Rent"), "3".into())]), [(at("Total"), "3".into())]);
    assert_eq!(now(&[(at("Rent"), "3".into()), (at("Heat"), "0.25".into())]), [(at("Total"), "3.25".into())]);
    let full = put(&d, &[("Rent", "3")]).unwrap();
    assert_eq!(totals(&full, &[(of(&full, "Rent").of, String::new())], &Cancel::new()).unwrap(), [(of(&full, "Total").of, String::new())]);
    // no one types over it
    assert_eq!(of(&put(&d, &[("Rent", "3"), ("Total", "9")]).unwrap(), "Total").value, "3");
    // a total of a total, put on later
    let more = made(&d, &[field(2, "All", 60.0, Making::Total(vec![Of::There(at("Total")), Of::There(at("Heat"))]))], &[]).unwrap();
    assert_eq!(of(&put(&more, &[("Heat", "2")]).unwrap(), "All").value, "4");
}

#[test]
fn other_programs_read_the_fields() {
    let d = made(&open(table(&objects(3))), &bill(), &[]).unwrap();
    if let Some(js) = other(&d, &["pdfinfo", "-js", "@"]) {
        assert!(js.contains("AFSimple_Calculate(\"SUM\", new Array (\"Rent\", \"Heat\"));"), "{js}");
    }
    if let Some(json) = other(&d, &["qpdf", "--json", "--json-key=acroform", "@"]) {
        for (name, kind) in [("Rent", "/Tx"), ("I have read it", "/Btn"), ("Paid by", "/Ch")] {
            assert!(json.contains(&format!("\"fullname\": \"{name}\"")) && json.contains(&format!("\"fieldtype\": \"{kind}\"")), "{json}");
        }
    }
    other(&d, &["qpdf", "--check", "@"]);
}

#[test]
fn a_field_taken_off_is_gone_with_what_was_in_it() {
    let start = open(stream(&objects(3)));
    let d = put(&made(&start, &bill(), &[]).unwrap(), &[("Rent", "Zebra"), ("Heat", "7")]).unwrap();
    let new = made(&d, &[], &[of(&d, "Rent").of]).unwrap();
    assert_eq!(on(&new, 0).iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Heat"]);
    assert!(!new.data().windows(5).any(|w| w == b"Zebra" || w == b"5a656"), "what was in it is not left behind");
    assert_eq!(of(&put(&new, &[("Heat", "8")]).unwrap(), "Total").value, "8");
    // all of them, and the pages look as at first
    let all: Vec<u32> = (0..3).flat_map(|p| on(&new, p)).map(|f| f.of).collect();
    let none = made(&new, &[], &all).unwrap();
    assert!((0..3).all(|p| on(&none, p).is_empty()) && !has_sums(&none));
    assert_eq!(shown(&none), shown(&start));
}

#[test]
fn of_round_buttons_with_one_name_one_answer_is_on() {
    let one = |page, name: &str, top, answer: &str| Made { bounds: [20.0, top, 34.0, top + 14.0], ..field(page, name, top, Making::One(answer.into())) };
    let start = open(stream(&objects(3)));
    // across two pages, one of them required, and another field that is called the same already
    let had = made(&start, &[field(2, "Pets", 20.0, text())], &[]).unwrap();
    let on_ = [one(0, "Pets", 20.0, "None"), one(0, "Rooms", 20.0 + 80.0, "Two"), one(0, "Pets", 45.0, "Zwölf Hühner"), Made { required: true, ..one(1, "Pets", 20.0, "Cat") }, one(1, "Rooms", 45.0, "Three")];
    let new = made(&had, &on_, &[]).unwrap();
    let pets: Vec<Field> = [on(&new, 0), on(&new, 1)].concat().into_iter().filter(|f| f.name == "Pets").collect();
    let states: Vec<&str> = pets.iter().map(|f| match &f.kind { Kind::Tick { state, one: true } => state.as_str(), k => panic!("{k:?}") }).collect();
    assert_eq!(states, ["None", "Zwölf Hühner", "Cat"]);
    assert!(pets.iter().all(|f| f.of == pets[0].of && f.required && f.value.is_empty()) && !of(&new, "Rooms").required && of(&new, "Rooms").of != pets[0].of);
    let put = |d: &Document, v: &str| open(fill(d, &[(pets[0].of, v.to_string())], &Cancel::new()).unwrap().data().to_vec());
    let (hens, cat) = (put(&new, "Zwölf Hühner"), put(&put(&new, "Zwölf Hühner"), "Cat"));
    assert!(on(&hens, 0).iter().filter(|f| f.name == "Pets").all(|f| f.value == "Zwölf Hühner"));
    assert_eq!((of(&cat, "Pets").value, of(&cat, "Rooms").value), ("Cat".into(), String::new()));
    // the dot is on the one that is picked, here and in poppler; the grey ring on all
    let dark = |d: &Document, page: usize, top: f64| {
        let c = Cancel::new();
        let b = d.render_page(&d.pages(&c).unwrap()[page], 4.0, &c).unwrap();
        let at = ((top + 7.0) as usize * 4 * b.width + 27 * 4) * 4;
        b.data[at] < 60
    };
    assert_eq!([(&new, 0, 45.0), (&hens, 0, 45.0), (&hens, 0, 20.0), (&hens, 1, 20.0), (&cat, 0, 45.0), (&cat, 1, 20.0)].map(|(d, p, t)| dark(d, p, t)), [false, true, false, false, false, true]);
    if let Some(json) = other(&hens, &["qpdf", "--json", "--json-key=acroform", "@"]) {
        assert_eq!((json.matches("\"isradiobutton\": true").count(), json.matches("\"value\": \"/Zwölf Hühner\"").count()), (5, 3), "{json}");
    }
    other(&hens, &["qpdf", "--check", "@"]);
    // taken off, all of its buttons go
    let off = made(&cat, &[], &[pets[0].of]).unwrap();
    assert_eq!([on(&off, 0), on(&off, 1), on(&off, 2)].concat().iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Rooms", "Rooms", "Pets"]);
    // the same answer twice, none, and the one that means none
    for bad in [vec![one(0, "A", 20.0, "Yes"), one(0, "A", 45.0, "Yes")], vec![one(0, "A", 20.0, " ")], vec![one(0, "A", 20.0, "Off")], vec![one(0, "A", 20.0, &"x".repeat(128))]] {
        assert!(made(&start, &bad, &[]).is_err());
    }
}

#[test]
fn a_name_is_a_name_once() {
    let d = made(&open(stream(&objects(2))), &[field(0, "Name", 20.0, text()), field(0, "Name", 45.0, text()), field(0, " St. Anna\n", 70.0, text())], &[]).unwrap();
    let d = made(&d, &[field(1, "Name", 20.0, text())], &[]).unwrap();
    let named = |f: &Field| { let o = d.get(commonty_pdf::ObjId::new(f.of, 0)).unwrap(); format!("{:?}", o.as_dict().unwrap()[&Name::new("T")]) };
    let all: Vec<Field> = [on(&d, 0), on(&d, 1)].concat();
    let set: std::collections::BTreeSet<String> = all.iter().map(named).collect();
    assert_eq!((all.len(), set.len()), (4, 4));
    assert!(all.iter().all(|f| f.value.is_empty()));
}

#[test]
fn what_is_no_field_is_refused() {
    let d = open(stream(&objects(2)));
    let one = |m: Made| made(&d, &[m], &[]).err();
    let base = field(0, "A", 20.0, text());
    assert_eq!(one(Made { name: "  ".into(), ..base.clone() }), Some(Refused::TooMuch));
    assert_eq!(one(Made { page: 9, ..base.clone() }), Some(Refused::OtherFile));
    assert_eq!(one(Made { bounds: [f64::NAN, 0.0, 50.0, 50.0], ..base.clone() }), Some(Refused::TooMuch));
    assert_eq!(one(Made { bounds: [20.0, 20.0, 22.0, 50.0], ..base.clone() }), Some(Refused::OffPage));
    assert_eq!(one(Made { bounds: [20.0, 20.0, 9e9, 50.0], ..base.clone() }), Some(Refused::OffPage));
    for kind in [Making::Choice(vec![]), Making::Choice(vec![" ".into()])] {
        assert_eq!(one(Made { kind, ..base.clone() }), Some(Refused::TooMuch));
    }
    for of in [vec![], vec![Of::New(4)], vec![Of::There(1)]] {
        assert_eq!(one(Made { kind: Making::Total(of), ..base.clone() }), Some(Refused::OtherFile));
    }
    assert_eq!(made(&d, &[], &[]).err(), Some(Refused::Unchanged));
    assert_eq!(made(&d, &[], &[1]).err(), Some(Refused::OtherFile));
}

fn lettered(face: Face, size: f64, color: [u8; 3]) -> Option<Letters> {
    Some(Letters { face, size, color })
}

#[test]
fn an_answer_is_written_in_the_font_size_and_colour_of_its_field() {
    let all = [(Face::Sans, "Helvetica"), (Face::SansBold, "Helvetica-Bold"), (Face::Serif, "Times-Roman"), (Face::SerifBold, "Times-Bold")];
    for f in [table(&objects(3)), stream(&objects(3))] {
        let on_: Vec<Made> = all.iter().enumerate().map(|(i, (face, base))| Made { letters: lettered(*face, 14.0, [200, 30, 30]), ..field(0, base, 130.0 + 30.0 * i as f64, text()) }).collect();
        let d = made(&open(f), &on_, &[]).unwrap();
        let full = put(&d, &all.map(|(_, base)| (base, "Müller & Söhne"))).unwrap();
        for (face, base) in all {
            let f = of(&full, base);
            assert_eq!((f.face, f.size, f.color), (face, 14.0, [200, 30, 30]));
        }
        // the viewer goes as far with each letter as was reckoned
        let flat = flat(&full, &Cancel::new()).unwrap();
        let page = &flat.pages(&Cancel::new()).unwrap()[0];
        let text = flat.page_text(page, &Cancel::new()).unwrap();
        for ((face, base), at) in all.iter().zip([0.0, 30.0, 60.0, 90.0]) {
            let of: Vec<_> = text.lines().into_iter().filter(|l| l.text.contains("Müller") && { let b = l.view_box(page); b[1] > 125.0 + at && b[3] < 155.0 + at }).collect();
            assert_eq!(of.len(), 1, "{base}: {:?}", text.lines().iter().map(|l| (l.text.clone(), l.view_box(page))).collect::<Vec<_>>());
            let b = of[0].view_box(page);
            assert!((b[2] - b[0] - face.width("Müller & Söhne", 14.0)).abs() < 0.2, "{base}: {b:?}");
        }
        if let Some(says) = other(&full, &["pdffonts", "@"]) {
            assert!(all.iter().all(|(_, base)| says.lines().any(|l| l.split_whitespace().next() == Some(base))), "{says}");
        }
        if let Some((_, rgb)) = support::poppler(&full, 0, 2) {
            assert!(rgb.as_chunks::<3>().0.iter().any(|p| p[0] > 180 && p[1] < 60 && p[2] < 60), "red");
        }
        other(&full, &["qpdf", "--check", "@"]);
    }
}

#[test]
fn a_field_s_letters_are_measured_as_they_are_drawn() {
    // every letter of each font, a box as wide as they are together
    let letters: Vec<String> = (0x21..=0xffu8).filter_map(|b| commonty_pdf::encoding::decode(commonty_pdf::encoding::Base::WinAnsi, b)).filter(|c| !c.is_whitespace() && *c != '\u{ad}' && *c != '\u{7f}').collect::<Vec<_>>().chunks(12).map(|c| c.iter().collect()).collect();
    for face in [Face::Sans, Face::SansBold, Face::Serif, Face::SerifBold] {
        let on_: Vec<Made> = letters.iter().enumerate().map(|(i, _)| Made { letters: lettered(face, 8.0, [0; 3]), ..field(0, &format!("n{i}"), 4.0 + 19.0 * i as f64, text()) }).collect();
        let d = made(&open(table(&objects(1))), &on_, &[]).unwrap();
        let names: Vec<String> = (0..letters.len()).map(|i| format!("n{i}")).collect();
        let full = put(&d, &names.iter().zip(&letters).map(|(n, l)| (n.as_str(), l.as_str())).collect::<Vec<_>>()).unwrap();
        let flat = flat(&full, &Cancel::new()).unwrap();
        let page = &flat.pages(&Cancel::new()).unwrap()[0];
        let glyphs = flat.page_text(page, &Cancel::new()).unwrap().glyphs;
        for l in &letters {
            let told: Vec<f64> = l.chars().map(|c| face.width(&c.to_string(), 8.0)).collect();
            let at = glyphs.windows(l.chars().count()).find(|w| w.iter().zip(l.chars()).all(|(g, c)| g.text == c.to_string())).unwrap_or_else(|| panic!("{face:?}: no {l}"));
            for ((g, w), c) in at.iter().zip(told).zip(l.chars()) {
                assert!((g.x1 - g.x0 - w).abs() < 0.03, "{face:?} {c}: {} and {w}", g.x1 - g.x0);
            }
        }
    }
}

#[test]
fn the_form_s_own_fonts_keep_their_names_and_sizes_have_an_end() {
    let start = made(&open(table(&objects(1))), &[field(0, "Old", 20.0, text())], &[]).unwrap();
    // its /TiBo is another font: the new field's gets a name of its own
    let mut bytes = start.data().to_vec();
    let at: Vec<usize> = bytes.windows(6).enumerate().filter(|(_, w)| *w == b"/Helv ").map(|(i, _)| i).collect();
    assert!(!at.is_empty());
    at.into_iter().for_each(|i| bytes[i..i + 6].copy_from_slice(b"/TiBo "));
    let d = open(bytes);
    let new = made(&d, &[Made { letters: lettered(Face::SerifBold, 0.0, [0; 3]), ..field(0, "New", 60.0, text()) }], &[]).unwrap();
    assert_eq!((of(&new, "New").face, of(&new, "Old").face), (Face::SerifBold, Face::Sans));
    for size in [3.0, 73.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(made(&d, &[Made { letters: lettered(Face::Sans, size, [0; 3]), ..field(0, "New", 60.0, text()) }], &[]).err(), Some(Refused::TooMuch), "{size}");
    }
}

#[test]
fn the_letters_of_a_field_that_is_there_change_and_its_answer_stays() {
    let of_two = |d: &Document| on(d, 0).into_iter().filter(|f| f.name == "Twice").collect::<Vec<_>>();
    let mut o = objects(3);
    o[5].1 = o[5].1.replace(" >>", " /Annots [13 0 R 14 0 R 15 0 R] >>");
    assert!(o[5].1.contains("/Annots"), "{}", o[5].1);
    o[0].1 = "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [12 0 R 15 0 R] /DR << /Font << /F9 << /Type /Font /Subtype /Type1 /BaseFont /Courier >> >> >> /DA (/F9 0 Tf 0 g) >> >>".into();
    let w = |rect: &str, more: &str| format!("<< /Type /Annot /Subtype /Widget /F 4 /Rect [{rect}] {more} >>");
    // one field in two places, the second with letters of its own, and a list
    for b in ["<< /FT /Tx /T (Twice) /V (M\\374ller) /DS (font: Courier 9pt) /Kids [13 0 R 14 0 R] >>".to_string(), w("40 200 200 220", "/Parent 12 0 R"), w("40 160 200 180", "/Parent 12 0 R /DA (/F9 7 Tf 1 0 0 rg)"),
        w("40 100 200 120", "/FT /Ch /Ff 131072 /T (Work) /Opt [[(e) (Employed)] [(x) (\\200 sworn)]] /V (e)")] {
        o.push((o.len() + 1, b));
    }
    for f in [table(&o), stream(&o)] {
        let d = open(f);
        let (twice, work) = (of(&d, "Twice"), of(&d, "Work"));
        let change = |d: &Document, on: &[Made], off: &[u32], l: &[(u32, Letters)]| Ok::<_, Refused>(open(make(d, on, off, l, &Cancel::new())?.data().to_vec()));
        let blue = Letters { face: Face::SerifBold, size: 13.0, color: [29, 78, 216] };
        let new = change(&d, &[], &[], &[(twice.of, blue)]).unwrap();
        assert!(new.data().starts_with(d.data()), "the original bytes are first, unchanged");
        let two = of_two(&new);
        assert_eq!(two.len(), 2);
        for f in &two {
            assert_eq!((f.face, f.size, f.color, f.value.as_str()), (blue.face, blue.size, blue.color, "Müller"));
        }
        assert_eq!(of(&new, "Work"), work);
        // it is seen so, in both places
        let page = flat(&new, &Cancel::new()).unwrap();
        let p = &page.pages(&Cancel::new()).unwrap()[0];
        let lines = page.page_text(p, &Cancel::new()).unwrap();
        let wide: Vec<f64> = lines.lines().iter().filter(|l| l.text == "Müller").map(|l| { let b = l.view_box(p); b[2] - b[0] }).collect();
        assert!(wide.len() == 2 && wide.iter().all(|w| (w - Face::SerifBold.width("Müller", 13.0)).abs() < 0.2), "{wide:?}");
        if let Some(says) = other(&new, &["pdffonts", "@"]) {
            assert!(says.contains("Times-Bold"), "{says}");
        }
        other(&new, &["qpdf", "--check", "@"]);
        // what is filled in then is written so too, and one save does all three
        assert_eq!(of_two(&put(&new, &[("Twice", "Neu")]).unwrap()).iter().map(|f| (f.face, f.size)).collect::<Vec<_>>(), [(blue.face, 13.0); 2]);
        let all = change(&d, &[field(0, "New", 300.0, text())], &[work.of], &[(twice.of, Letters { size: 0.0, ..blue })]).unwrap();
        assert_eq!((of_two(&all).len(), of(&all, "New").face, on(&all, 0).len()), (2, Face::Sans, 3));
        // a list says what is shown for its value, not the value
        let list = change(&d, &[], &[], &[(work.of, blue)]).unwrap();
        assert_eq!((of(&list, "Work").value.as_str(), of(&list, "Work").face), ("e", blue.face));
        for (off, l, why) in [
            (vec![work.of], vec![(work.of, blue)], Refused::OtherFile), (vec![], vec![(1, blue)], Refused::OtherFile), (vec![], vec![(work.of, blue); 2], Refused::OtherFile),
            (vec![], vec![(work.of, Letters { size: 100.0, ..blue })], Refused::TooMuch),
        ] {
            assert_eq!(change(&d, &[], &off, &l).err(), Some(why));
        }
    }
}

#[test]
fn letters_that_cannot_be_written_and_tick_boxes_keep_their_looks() {
    let l = Letters { face: Face::Sans, size: 9.0, color: [0; 3] };
    let mut o = objects(1);
    let at = o.iter().position(|(_, b)| b.contains("/Type /Page /")).unwrap();
    let n = o.len() + 1;
    o[at].1 = o[at].1.replace(" >>", &format!(" /Annots [{n} 0 R {} 0 R] >>", n + 1));
    o[0].1 = format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{n} 0 R {} 0 R] >> >>", n + 1);
    o.push((n, "<< /Type /Annot /Subtype /Widget /Rect [40 200 200 220] /FT /Tx /T (Name) /V <FEFF04180432> >>".into()));
    o.push((n + 1, "<< /Type /Annot /Subtype /Widget /Rect [40 160 60 180] /FT /Btn /T (Tick) >>".into()));
    let d = open(table(&o));
    let change = |name: &str| make(&d, &[], &[], &[(of(&d, name).of, l)], &Cancel::new()).err();
    assert_eq!((change("Name"), change("Tick")), (Some(Refused::Letter('И')), Some(Refused::OtherFile)));
}
