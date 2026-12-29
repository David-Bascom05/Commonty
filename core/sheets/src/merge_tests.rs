use crate::package::Package;
use crate::shift_tests::{file, full, has, SHEET};
use crate::tests::{book, converted, set, NOW};
use crate::{empty, Area, Book, Merge, Value};

fn area(top: u32, left: u32, bottom: u32, right: u32) -> Area {
    Area { top, left, bottom, right }
}
fn typed(cells: &[(&str, &str)]) -> Book {
    let mut b = Book::open(empty().unwrap()).unwrap();
    set(&mut b, 0, cells).unwrap();
    b.kept(b.mark());
    b
}
fn saved(b: &Book) -> String {
    file(&b.save().unwrap(), SHEET)
}
fn number(b: &Book, r: u32, c: u32) -> f64 {
    match b.value(0, r, c) { Value::Number(n) => n, v => panic!("{v:?}") }
}

#[test]
fn merged_cells_keep_the_first_and_say_how_many_others_are_gone() {
    let mut b = typed(&[("A1", "Plan"), ("B1", "2"), ("B2", "3"), ("D1", "=SUM(A1:B2)"), ("E1", "=B2")]);
    let before = Package::open(b.save().unwrap()).unwrap().packed();
    assert_eq!(number(&b, 0, 3), 5.0);
    let (c, lost) = b.merge(0, area(0, 0, 1, 1), Merge::Center, NOW).unwrap();
    assert_eq!((lost, c.at, c.file.is_some(), c.undo, c.unsaved), (2, Some((0, 0, 0)), true, true, true));
    // what used the others counts without them
    assert_eq!((b.value(0, 0, 0), b.value(0, 1, 1), number(&b, 0, 3), number(&b, 0, 4)), (Value::Text("Plan".into()), Value::Empty, 0.0, 0.0));
    let xml = saved(&b);
    assert!(xml.contains(r#"</sheetData><mergeCells count="1"><mergeCell ref="A1:B2"/></mergeCells>"#), "{xml}");
    has(&b.save().unwrap(), "xl/styles.xml", &[r#"horizontal="center""#]);
    // one of them can't be typed into, and all are one step back
    assert!(set(&mut b, 0, &[("B2", "1")]).unwrap_err().0.contains("merged"));
    let c = b.undo();
    assert!(!c.unsaved && c.file.is_some());
    assert_eq!((number(&b, 1, 1), number(&b, 0, 3)), (3.0, 5.0));
    assert_eq!(Package::open(b.save().unwrap()).unwrap().packed(), before);
    b.redo();
    assert_eq!(number(&b, 0, 3), 0.0);
}

#[test]
fn where_the_first_is_empty_the_next_goes_there_and_formulas_go_on_meaning_it() {
    let mut b = typed(&[("B2", "7"), ("C2", "=B2+1"), ("E1", "=B2*2")]);
    assert_eq!(b.merge(0, area(0, 0, 1, 1), Merge::One, NOW).unwrap().1, 0);
    assert_eq!((number(&b, 0, 0), number(&b, 1, 2), number(&b, 0, 4)), (7.0, 8.0, 14.0));
    assert_eq!((b.formula(0, 0, 4).as_deref(), b.formula(0, 1, 2).as_deref()), (Some("A1*2"), Some("A1+1")));
}

#[test]
fn each_row_is_merged_by_itself_and_all_are_taken_apart() {
    let mut b = typed(&[("A1", "a"), ("B1", "b"), ("B2", "c"), ("C3", "d"), ("A3", "e")]);
    assert_eq!(b.merge(0, area(0, 0, 2, 2), Merge::Rows, NOW).unwrap().1, 2);
    assert_eq!((0..3).map(|r| b.value(0, r, 0)).collect::<Vec<_>>(), ["a", "c", "e"].map(|t| Value::Text(t.into())));
    assert!(saved(&b).contains(r#"<mergeCells count="3"><mergeCell ref="A1:C1"/><mergeCell ref="A2:C2"/><mergeCell ref="A3:C3"/></mergeCells>"#));
    // one in place of those within it
    b.merge(0, area(0, 0, 1, 2), Merge::One, NOW).unwrap();
    assert!(saved(&b).contains(r#"<mergeCells count="2"><mergeCell ref="A3:C3"/><mergeCell ref="A1:C2"/></mergeCells>"#));
    // half of one is not chosen
    assert!(b.merge(0, area(0, 0, 0, 3), Merge::One, NOW).unwrap_err().0.contains("Choose all of those"));
    // any cell of one takes it apart
    b.merge(0, area(1, 1, 2, 1), Merge::Apart, NOW).unwrap();
    assert!(!saved(&b).contains("mergeCell"));
    b.kept(b.mark());
    for (a, how) in [(area(0, 0, 9, 9), Merge::Apart), (area(0, 0, 0, 0), Merge::Center), (area(0, 0, 5, 0), Merge::Rows)] {
        assert!(b.merge(0, a, how, NOW).unwrap().0.file.is_none() && !b.unsaved(), "{how:?}");
    }
    // whole columns
    b.merge(0, area(0, 4, 1_048_575, 5), Merge::One, NOW).unwrap();
    assert!(saved(&b).contains(r#"ref="E1:F1048576""#));
}

#[test]
fn cells_that_can_t_be_merged_say_why_and_nothing_changes() {
    let mut b = Book::open(full()).unwrap();
    for (a, how, why) in [(area(7, 0, 7, 1), Merge::One, "formula over several"), (area(2, 0, 2, 1), Merge::One, "Choose all"), (area(0, 0, 20_000, 1), Merge::Rows, "more rows"), (area(3, 0, 1, 1), Merge::One, "damaged"), (area(0, 0, 1_048_576, 1), Merge::One, "damaged")] {
        assert!(b.merge(0, a, how, NOW).unwrap_err().0.contains(why), "{a:?} {how:?}");
    }
    assert!(!b.unsaved() && b.merge(99, area(0, 0, 1, 1), Merge::One, NOW).is_err());
    let locked = |more: &str| Book::open(book(&[("One", &format!(r#"<sheetData><row r="1"><c r="A1"><v>5</v></c></row></sheetData>{more}"#))], &[], "")).unwrap();
    assert!(locked(r#"<sheetProtection sheet="1"/>"#).merge(0, area(0, 0, 0, 1), Merge::One, NOW).unwrap_err().0.contains("protected"));
    // after a filter, before the rules; those there stay letter by letter
    let mut b = Book::open(full()).unwrap();
    b.merge(0, area(5, 1, 5, 2), Merge::One, NOW).unwrap();
    assert!(saved(&b).contains(r#"<autoFilter ref="A1:B4"/><mergeCells count="3"><mergeCell ref="A3:A4"/><mergeCell ref="F3:G3"/><mergeCell ref="B6:C6"/></mergeCells>"#));
    let mut b = locked(r#"<autoFilter ref="A1:B4"/><pageMargins left="1"/>"#);
    b.merge(0, area(0, 0, 0, 1), Merge::One, NOW).unwrap();
    assert!(saved(&b).contains(r#"<autoFilter ref="A1:B4"/><mergeCells count="1"><mergeCell ref="A1:B1"/></mergeCells><pageMargins left="1"/>"#));
}

#[test]
fn rows_and_columns_are_frozen_as_excel_writes_it() {
    let mut b = typed(&[("A1", "a"), ("C5", "=A1")]);
    let views = |b: &Book| { let x = saved(b); x.split("<sheetViews>").nth(1).and_then(|x| x.split("</sheetViews>").next()).unwrap_or("").to_string() };
    let was = views(&b);
    let c = b.freeze(0, 1, 0, NOW).unwrap();
    assert!(c.file.is_some() && c.undo && c.unsaved);
    assert_eq!(views(&b), r#"<sheetView tabSelected="1" workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/><selection pane="bottomLeft"/></sheetView>"#);
    b.freeze(0, 2, 3, NOW).unwrap();
    assert_eq!(views(&b), r#"<sheetView tabSelected="1" workbookViewId="0"><pane xSplit="3" ySplit="2" topLeftCell="D3" activePane="bottomRight" state="frozen"/><selection pane="topRight"/><selection pane="bottomLeft"/><selection pane="bottomRight"/></sheetView>"#);
    b.freeze(0, 0, 0, NOW).unwrap();
    assert!(!views(&b).contains("pane"));
    b.kept(b.mark());
    assert!(b.freeze(0, 0, 0, NOW).unwrap().file.is_none() && !b.unsaved());
    for _ in 0..3 { b.undo(); }
    assert_eq!(views(&b), was);
    // a view scrolled, laid out as pages, with a choice of its own; none at all; and an empty list
    let of = |v: &str| Book::open(book(&[("One", &format!(r#"{v}<sheetData><row r="1"><c r="A1"><v>5</v></c></row></sheetData>"#))], &[], "")).unwrap();
    let mut b = of(r#"<sheetViews><sheetView view="pageLayout" topLeftCell="A40" workbookViewId="0"><selection activeCell="B9" sqref="B9"/><pivotSelection/></sheetView></sheetViews>"#);
    b.freeze(0, 0, 1, NOW).unwrap();
    assert_eq!(views(&b), r#"<sheetView workbookViewId="0"><pane xSplit="1" topLeftCell="B1" activePane="topRight" state="frozen"/><selection activeCell="B9" sqref="B9" pane="topRight"/><pivotSelection/></sheetView>"#);
    b.freeze(0, 0, 0, NOW).unwrap();
    assert_eq!(views(&b), r#"<sheetView workbookViewId="0"><selection activeCell="B9" sqref="B9"/><pivotSelection/></sheetView>"#);
    for v in ["", "<sheetViews/>", r#"<sheetPr/><dimension ref="A1"/>"#] {
        let mut b = of(v);
        assert!(b.freeze(0, 0, 0, NOW).unwrap().file.is_none());
        b.freeze(0, 1, 0, NOW).unwrap();
        let xml = saved(&b);
        assert!(xml.matches("<sheetViews").count() == 1 && xml.contains("</sheetViews><sheetData>"), "{xml}");
    }
    assert!(b.freeze(0, 1_048_576, 0, NOW).is_err() && b.freeze(0, 0, 16_384, NOW).is_err() && b.freeze(9, 1, 0, NOW).is_err());
}

#[test]
fn libreoffice_reads_what_was_merged_and_frozen() {
    let mut b = typed(&[("A1", "Plan"), ("B1", "2"), ("A3", "x")]);
    b.merge(0, area(0, 0, 1, 2), Merge::Center, NOW).unwrap();
    b.freeze(0, 2, 1, NOW).unwrap();
    let bytes = b.save().unwrap();
    let Some(all) = converted(&bytes, "fods", "fods") else { eprintln!("LibreOffice is not installed: not looked at"); return };
    assert!(all[0].contains(r#"table:number-columns-spanned="3" table:number-rows-spanned="2""#));
    // it says what stands still only in a file of the same kind
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("in.xlsx"), bytes).unwrap();
    std::process::Command::new("soffice").arg(format!("-env:UserInstallation=file://{}/profile", dir.path().display())).args(["--headless", "--convert-to", "xlsx", "--outdir"]).arg(dir.path().join("out")).arg(dir.path().join("in.xlsx")).output().unwrap();
    has(&std::fs::read(dir.path().join("out/in.xlsx")).unwrap(), SHEET, &[r#"<pane xSplit="1" ySplit="2" topLeftCell="B3" activePane="bottomRight" state="frozen"/>"#, r#"<mergeCell ref="A1:C2"/>"#]);
}

/// SHEETS_REAL=<folder> SHEETS_OUT=<folder> cargo test -p commonty-sheets real_ -- --nocapture
#[test]
fn real_workbooks_are_merged_frozen_and_as_they_were() {
    let Ok(dir) = std::env::var("SHEETS_REAL") else { return };
    let out = std::env::var("SHEETS_OUT").ok();
    let (mut merged, mut frozen, mut refused) = (0, 0, std::collections::BTreeMap::<&str, usize>::new());
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        let Ok(mut b) = Book::open(std::fs::read(f.path()).unwrap_or_default()) else { continue };
        let Ok(first) = b.save() else { continue };
        let mut steps = 0;
        for s in 0..b.sheets.len() {
            if b.sheets[s].file.is_none() { continue }
            for r in [1, 4] {
                match b.merge(s, area(r, 0, r + 1, 2), [Merge::Center, Merge::Rows][s % 2], NOW) {
                    Ok(_) => { merged += 1; steps += 1 }
                    Err(e) => { *refused.entry(e.0).or_default() += 1; if e.0.contains("safely") { println!("LOST {name} {s}") } }
                }
            }
            match b.freeze(s, 2, 1, NOW) {
                Ok(_) => { frozen += 1; steps += 1 }
                Err(e) => println!("NOT FROZEN {name} {s}: {}", e.0),
            }
        }
        match b.save() {
            Ok(new) => if let Some(out) = &out { std::fs::write(format!("{out}/{name}"), new).unwrap() },
            Err(e) => println!("NOT SAVED {name}: {}", e.0),
        }
        for _ in 0..steps { b.undo(); }
        let packed = |x: Vec<u8>| Package::open(x).unwrap().packed();
        if packed(b.save().unwrap()) != packed(first) { println!("OTHER {name}") }
    }
    println!("DONE merged {merged}, frozen {frozen}, refused {refused:?}");
}
