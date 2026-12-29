//! Fields put on a page and taken off, and totals, as other programs read them too
mod support;
use commonty_pdf::{Cancel, Document, Name};
use commonty_pdf_edit::{fields, fill, has_sums, make, save, totals, Arrangement, Field, How, Kind, Made, Making, Of, Refused};
use support::{objects, open, shown, stream, table};

fn field(page: usize, name: &str, top: f64, kind: Making) -> Made {
    Made { page, bounds: [20.0, top, 140.0, top + 18.0], name: name.into(), required: false, kind }
}
fn text() -> Making {
    Making::Text { lines: false }
}
fn on(d: &Document, page: usize) -> Vec<Field> {
    fields(d, &d.pages(&Cancel::new()).unwrap()[page])
}
fn made(d: &Document, on: &[Made], off: &[u32]) -> Result<Document, Refused> {
    Ok(open(make(d, on, off, &Cancel::new())?.data().to_vec()))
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
