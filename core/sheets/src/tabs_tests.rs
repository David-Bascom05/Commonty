use crate::package::Package;
use crate::shift_tests::{file, formula, full, has, OF, SHEET};
use crate::tests::{book, budget, libreoffice, number, set, value, BUDGET, NOW};
use crate::{Book, Changed, Refused, Tab, Value};

const MAIN: &str = "xl/workbook.xml";

fn names(b: &Book) -> Vec<&str> {
    b.sheets.iter().map(|s| &*s.name).collect()
}
fn rename(b: &mut Book, sheet: usize, name: &str) -> Result<Changed, Refused> {
    b.tab(&Tab::Rename { sheet, name: name.into() }, NOW)
}
fn opened(b: &mut Book) -> (Vec<u8>, Book) {
    let bytes = b.save().unwrap();
    (bytes.clone(), Book::open(bytes).unwrap())
}

#[test]
fn a_sheet_put_in_is_empty_and_can_be_typed_in() {
    let mut b = Book::open(budget()).unwrap();
    let c = b.tab(&Tab::Add { after: 0 }, NOW).unwrap();
    assert_eq!((names(&b), c.at, c.file.is_some(), c.undo, c.unsaved), (vec!["Budget", "Sheet1", "Next"], Some((1, 0, 0)), true, true, true));
    set(&mut b, 1, &[("B2", "=Budget!B4+1"), ("A1", "hello")]).unwrap();
    // the next one takes the first name that is free
    b.tab(&Tab::Add { after: 2 }, NOW).unwrap();
    let (bytes, new) = opened(&mut b);
    assert_eq!((names(&new), value(&new, 1, "B2"), value(&new, 1, "A1"), value(&new, 2, "A1")), (vec!["Budget", "Sheet1", "Next", "Sheet2"], number(2001.0), Value::Text("hello".into()), number(4000.0)));
    has(&bytes, "[Content_Types].xml", &["/xl/worksheets/sheet3.xml", "/xl/worksheets/sheet4.xml"]);
    has(&bytes, MAIN, &[r#"<sheet name="Sheet1" sheetId="3" r:id="rId3"/><sheet name="Next""#]);
    // what was there is so byte by byte
    let (old, now) = (Package::open(budget()).unwrap().packed(), Package::open(bytes).unwrap().packed());
    for f in [SHEET, "xl/worksheets/sheet2.xml", "xl/styles.xml", "xl/sharedstrings.xml"] {
        assert_eq!(old[f], now[f], "{f}");
    }
    // and back: to the sheet one stood on
    b.undo();
    b.undo();
    let c = b.undo();
    assert_eq!((names(&b), c.at, c.unsaved), (vec!["Budget", "Next"], Some((0, 0, 0)), false));
    assert_eq!((b.redo().at, names(&b)), (Some((1, 0, 0)), vec!["Budget", "Sheet1", "Next"]));
}

#[test]
fn what_says_a_sheets_name_says_the_new_one() {
    let mut b = Book::open(full()).unwrap();
    let c = rename(&mut b, 0, "Bob's plan & more").unwrap();
    assert_eq!((c.at, names(&b)), (Some((0, 0, 0)), vec!["Bob's plan & more", "Next"]));
    assert_eq!((formula(&b, 1, "A1"), formula(&b, 1, "B1"), value(&b, 1, "A1")), ("'Bob''s plan & more'!B3+'Bob''s plan & more'!$B$6".into(), "B3".into(), number(80.0)));
    let (bytes, new) = opened(&mut b);
    assert_eq!(names(&new), ["Bob's plan & more", "Next"]);
    has(&bytes, MAIN, &["'Bob''s plan &amp; more'!$B$2:$B$4<", "'Bob''s plan &amp; more'!$1:$1<", r#"localSheetId="0""#]);
    has(&bytes, SHEET, &["<xm:f>'Bob''s plan &amp; more'!B2:B4</xm:f>", r#"location="Next!A1""#]);
    has(&bytes, "xl/charts/chart1.xml", &["<c:f>'Bob''s plan &amp; more'!$B$2:$B$4</c:f>"]);
    has(&bytes, "xl/drawings/drawing1.xml", &["textlink=\"'Bob''s plan &amp; more'!$B$6\""]);
    // a link to it follows; other sheets, texts and a name like it do not
    let mut b = Book::open(book(&[("Next", r#"<sheetData><row r="1"><c r="A1"><f>"Next!A1"&amp;NextOne!A1&amp;NEXT!B1</f><v>0</v></c></row></sheetData><hyperlinks><hyperlink ref="A3" location="Next!A1"/><hyperlink ref="A4" location="no place!"/></hyperlinks>"#), ("NextOne", "<sheetData/>")], &[], "")).unwrap();
    rename(&mut b, 0, "Later").unwrap();
    assert_eq!(formula(&b, 0, "A1"), r#""Next!A1"&NextOne!A1&Later!B1"#);
    has(&b.save().unwrap(), SHEET, &[r#"location="Later!A1""#, r#"location="no place!""#]);
    // in other letters alone, and one that is a word of its own
    rename(&mut b, 0, "LATER").unwrap();
    rename(&mut b, 0, "true").unwrap();
    assert_eq!(formula(&b, 0, "A1"), r#""Next!A1"&NextOne!A1&'true'!B1"#);
}

#[test]
fn a_name_that_excel_would_not_open_is_refused() {
    let mut b = Book::open(budget()).unwrap();
    for bad in ["", "  ", "a/b", "a:b", "[a]", "a*", "'a", "a'", "History", "next", "a\nb", "12345678901234567890123456789012"] {
        assert!(rename(&mut b, 0, bad).is_err(), "{bad:?}");
    }
    assert!(!b.unsaved());
    // its own name again is no change
    assert!(!rename(&mut b, 0, "Budget").unwrap().unsaved);
    rename(&mut b, 0, "1234567890123456789012345678901").unwrap();
}

fn three() -> Vec<u8> {
    let one = |t: &str| format!(r#"<sheetData><row r="1"><c r="A1"><f>{t}</f><v>5</v></c></row></sheetData>"#);
    let names = r#"<bookViews><workbookView activeTab="1"/></bookViews><definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">One!$A$1</definedName><definedName name="Here" localSheetId="2">Three!$A$1</definedName></definedNames>"#;
    book(&[("One", &one("2+3")), ("Two", &one("One!A1")), ("Three", &one("Two!A1"))], &[], names)
}

#[test]
fn a_sheet_moved_takes_its_names_and_the_open_one_stays_open() {
    let mut b = Book::open(three()).unwrap();
    let c = b.tab(&Tab::Move { sheet: 0, to: None }, NOW).unwrap();
    assert_eq!((names(&b), c.at), (vec!["Two", "Three", "One"], Some((2, 0, 0))));
    let (bytes, new) = opened(&mut b);
    assert_eq!((names(&new), formula(&new, 0, "A1"), value(&new, 1, "A1")), (vec!["Two", "Three", "One"], "One!A1".into(), number(5.0)));
    has(&bytes, MAIN, &[r#"name="_xlnm.Print_Area" localSheetId="2">One"#, r#"name="Here" localSheetId="1">Three"#, r#"activeTab="0""#]);
    // to the left, before another; and where it is already
    b.tab(&Tab::Move { sheet: 2, to: Some(1) }, NOW).unwrap();
    assert_eq!(names(&b), ["Two", "One", "Three"]);
    b.kept(b.mark());
    assert!(!b.tab(&Tab::Move { sheet: 1, to: Some(1) }, NOW).unwrap().unsaved && !b.tab(&Tab::Move { sheet: 1, to: Some(2) }, NOW).unwrap().unsaved);
    let c = b.undo();
    assert_eq!((names(&b), c.at), (vec!["Two", "Three", "One"], Some((2, 0, 0))));
}

#[test]
fn what_meant_a_sheet_taken_out_says_so() {
    let mut b = Book::open(three()).unwrap();
    let c = b.tab(&Tab::Delete { sheet: 1 }, NOW).unwrap();
    assert_eq!((names(&b), c.at), (vec!["One", "Three"], Some((1, 0, 0))));
    assert_eq!((formula(&b, 1, "A1"), value(&b, 1, "A1"), value(&b, 0, "A1")), ("#REF!".into(), Value::Error("#REF!".into()), number(5.0)));
    let (bytes, new) = opened(&mut b);
    assert_eq!((names(&new), value(&new, 1, "A1")), (vec!["One", "Three"], Value::Error("#REF!".into())));
    has(&bytes, MAIN, &[r#"localSheetId="0">One"#, r#"localSheetId="1">Three"#, r#"activeTab="1""#]);
    assert!(!Package::open(bytes.clone()).unwrap().has("xl/worksheets/sheet2.xml"));
    assert!(!file(&bytes, "[Content_Types].xml").contains("sheet2.xml") && !file(&bytes, "xl/_rels/workbook.xml.rels").contains("sheet2.xml"));
    // back whole, to where it was
    let c = b.undo();
    assert_eq!((names(&b), c.at, value(&b, 2, "A1")), (vec!["One", "Two", "Three"], Some((1, 0, 0)), number(5.0)));
    // the first, with a name of its own
    b.tab(&Tab::Delete { sheet: 0 }, NOW).unwrap();
    assert!(!file(&b.save().unwrap(), MAIN).contains("Print_Area"));
    // one is left at last
    b.tab(&Tab::Delete { sheet: 0 }, NOW).unwrap();
    assert!(b.tab(&Tab::Delete { sheet: 0 }, NOW).unwrap_err().0.contains("only sheet"));
}

#[test]
fn nothing_of_a_sheet_taken_out_is_left_in_the_file() {
    // its pictures, notes and charts, and the texts no other sheet has
    let mut b = Book::open(full()).unwrap();
    b.tab(&Tab::Delete { sheet: 0 }, NOW).unwrap();
    assert_eq!((formula(&b, 0, "A1"), value(&b, 0, "A1")), ("#REF!+#REF!".into(), Value::Error("#REF!".into())));
    let left = Package::open(b.save().unwrap()).unwrap().names();
    assert!(!left.iter().any(|n| n.contains("drawing") || n.contains("comments") || n.contains("sheet1")), "{left:?}");
    let other = r#"<sheetData><row r="1"><c r="A1" t="s"><v>1</v></c></row></sheetData>"#;
    let mut b = Book::open(book(&[("Budget", BUDGET), ("Other", other)], &[], "")).unwrap();
    b.tab(&Tab::Delete { sheet: 0 }, NOW).unwrap();
    let (bytes, new) = opened(&mut b);
    let texts = file(&bytes, "xl/sharedStrings.xml");
    assert!(!texts.contains("Rent") && texts.contains("Food"), "{texts}");
    assert_eq!(value(&new, 0, "A1"), Value::Text("Food & drink".into()));
}

#[test]
fn what_can_not_follow_refuses_the_change_and_leaves_all_as_it_was() {
    let several = book(&[("One", r#"<sheetData><row r="1"><c r="A1"><f>SUM(Two:Three!A1)</f><v>0</v></c></row></sheetData>"#), ("Two", "<sheetData/>"), ("Three", "<sheetData/>")], &[], "");
    let mut b = Book::open(several.clone()).unwrap();
    for what in [Tab::Rename { sheet: 1, name: "New".into() }, Tab::Move { sheet: 1, to: None }, Tab::Delete { sheet: 1 }] {
        assert!(b.tab(&what, NOW).unwrap_err().0.contains("several sheets"), "{what:?}");
    }
    let locked = book(&[("One", "<sheetData/>"), ("Two", "<sheetData/>")], &[], r#"<workbookProtection lockStructure="1"/>"#);
    let mut b2 = Book::open(locked).unwrap();
    for what in [Tab::Add { after: 0 }, Tab::Rename { sheet: 1, name: "New".into() }, Tab::Move { sheet: 1, to: Some(0) }, Tab::Delete { sheet: 1 }] {
        assert!(b2.tab(&what, NOW).unwrap_err().0.contains("protected"), "{what:?}");
    }
    let rels = |kind: &str, to: &str| format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="x" Type="{OF}/{kind}" Target="{to}"/></Relationships>"#);
    let pivot = book(&[("One", "<sheetData/>"), ("Two", "<sheetData/>")], &[("xl/worksheets/_rels/sheet1.xml.rels", &rels("pivotTable", "../pivotTables/p.xml")), ("xl/pivotTables/p.xml", r#"<pivotTableDefinition><location ref="A1:B2"/></pivotTableDefinition>"#)], "");
    assert!(Book::open(pivot).unwrap().tab(&Tab::Delete { sheet: 0 }, NOW).unwrap_err().0.contains("pivot"));
    let table = r#"<table id="1" name="Costs" displayName="Costs" ref="A1:A3"><tableColumns count="1"><tableColumn id="1" name="Cost"/></tableColumns></table>"#;
    let tables = book(&[("One", "<sheetData/>"), ("Two", r#"<sheetData><row r="1"><c r="A1"><f>SUM(Costs[Cost])</f><v>0</v></c></row></sheetData>"#)], &[("xl/worksheets/_rels/sheet1.xml.rels", &rels("table", "../tables/t.xml")), ("xl/tables/t.xml", table)], "");
    let mut t = Book::open(tables).unwrap();
    assert!(t.tab(&Tab::Delete { sheet: 0 }, NOW).unwrap_err().0.contains("table of this one"));
    rename(&mut t, 0, "New").unwrap();
    assert_eq!(formula(&t, 1, "A1"), "SUM(Costs[Cost])");
    assert!(!b.unsaved() && !b2.unsaved() && b.package.bytes() == several);
    // a hidden one is not left alone
    let mut bytes = Package::open(budget()).unwrap();
    let main = bytes.text(MAIN).unwrap().replace(r#"name="Next""#, r#"name="Next" state="hidden""#);
    bytes = Package::open(bytes.with(&[(MAIN.to_string(), Some(main))].into()).unwrap()).unwrap();
    let mut b = Book::open(bytes.bytes().to_vec()).unwrap();
    assert!(b.tab(&Tab::Delete { sheet: 0 }, NOW).unwrap_err().0.contains("only sheet"));
    assert!(rename(&mut b, 0, "Next").unwrap_err().0.contains("hidden"));
}

#[test]
fn libreoffice_reads_a_file_whose_sheets_changed() {
    let mut b = Book::open(three()).unwrap();
    b.tab(&Tab::Add { after: 2 }, NOW).unwrap();
    set(&mut b, 3, &[("A1", "=One!A1*2")]).unwrap();
    rename(&mut b, 0, "Bob's one").unwrap();
    b.tab(&Tab::Move { sheet: 3, to: Some(0) }, NOW).unwrap();
    b.tab(&Tab::Delete { sheet: 3 }, NOW).unwrap();
    let Some(sheets) = libreoffice(&b.save().unwrap(), 3) else { eprintln!("LibreOffice is not installed: not looked at"); return };
    let mut all: Vec<&str> = sheets.iter().map(|s| s.trim().trim_matches('"')).collect();
    all.sort_unstable();
    assert_eq!(all, ["10", "5", "5"]);
}

/// Every sheet of real workbooks named anew, moved, and taken out:
/// SHEETS_REAL=<folder> SHEETS_OUT=<folder> cargo test --release -p commonty-sheets real_ -- --nocapture
#[test]
fn real_workbooks_keep_their_results_when_their_sheets_change() {
    let Ok(dir) = std::env::var("SHEETS_REAL") else { return };
    let out = std::env::var("SHEETS_OUT").ok();
    let (mut done, mut refused) = (0, std::collections::BTreeMap::<&str, usize>::new());
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        let bytes = std::fs::read(f.path()).unwrap_or_default();
        let Ok(b) = Book::open(bytes.clone()) else { continue };
        let last = b.sheets.len() - 1;
        for (kind, what) in [("add", Tab::Add { after: 0 }), ("name", Tab::Rename { sheet: 0, name: "Q'1 new".into() }), ("move", Tab::Move { sheet: 0, to: None }), ("gone", Tab::Delete { sheet: last })] {
            let mut b = Book::open(bytes.clone()).unwrap();
            let c = match b.tab(&what, NOW) {
                Ok(c) => c,
                Err(e) => { *refused.entry(e.0).or_default() += 1; if e.0.contains("safely") { println!("LOST {name} {kind}"); } continue }
            };
            if !c.unsaved { continue }
            let new = match b.save() { Ok(n) => n, Err(e) => { println!("NOT SAVED {name} {kind}: {}", e.0); continue } };
            // named back, every formula is as it was
            if kind == "name" {
                let old = Book::open(bytes.clone()).unwrap();
                rename(&mut b, 0, &old.sheets[0].name).unwrap();
                let quiet = |s: String| s.replace('\'', "").to_lowercase();
                for ((s, r, c), _) in old.formulas_in() {
                    let (x, y) = (old.formula(s, r, c).map(quiet), b.formula(s, r, c).map(quiet));
                    if x != y || (old.value(s, r, c) != b.value(s, r, c) && !old.formulas[old.sheets[s].get(r, c).unwrap().formula as usize].again) { println!("OTHER {name} {s} {r} {c}: {x:?} {y:?} {:?} {:?}", old.value(s, r, c), b.value(s, r, c)); break }
                }
            }
            done += 1;
            if let Some(out) = &out { std::fs::write(format!("{out}/{kind}-{name}"), new).unwrap(); }
        }
    }
    println!("DONE {done}, refused {refused:?}");
}

#[test]
fn a_sheet_said_in_a_text_is_looked_for_again_and_what_uses_another_file_stays() {
    let one = r#"<sheetData><row r="1"><c r="A1"><f>INDIRECT("Two!A1")</f><v>7</v></c><c r="B1"><f>Far+1</f><v>8</v></c><c r="C1"><f>[1]Other!A1</f><v>9</v></c></row></sheetData>"#;
    let two = r#"<sheetData><row r="1"><c r="A1"><v>7</v></c></row></sheetData>"#;
    let file = book(&[("One", one), ("Two", two)], &[], r#"<definedNames><definedName name="Far">INDIRECT("Two!$A$1")</definedName></definedNames>"#);
    for what in [Tab::Rename { sheet: 1, name: "New".into() }, Tab::Delete { sheet: 1 }] {
        let mut b = Book::open(file.clone()).unwrap();
        b.tab(&what, NOW).unwrap();
        let lost = Value::Error("#REF!".into());
        assert_eq!((value(&b, 0, "A1"), value(&b, 0, "B1"), value(&b, 0, "C1")), (lost.clone(), lost, number(9.0)), "{what:?}");
    }
}
