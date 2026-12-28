use crate::filter::{Filter, Keep};
use crate::formula::Area;
use crate::shift_tests::{file, has, OF, SHEET};
use crate::tests::{book, number, set, value, NOW};
use crate::{Book, Changed, Refused};

const ROWS: &str = r#"<sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Name</t></is></c><c r="B1" t="inlineStr"><is><t>Cost</t></is></c></row><row r="2" ht="30"><c r="A2" t="inlineStr"><is><t>pear</t></is></c><c r="B2"><v>30</v></c></row><row r="3" hidden="1"><c r="A3" t="inlineStr"><is><t>fig</t></is></c><c r="B3"><v>10</v></c></row><row r="5"><c r="A5" t="inlineStr"><is><t>fig</t></is></c><c r="B5"><v>5</v></c></row><row r="8"><c r="B8"><f>SUBTOTAL(9,B2:B5)</f><v>45</v></c><c r="C8"><f>SUM(B2:B5)</f><v>45</v></c></row></sheetData>"#;
fn area(s: &str) -> Area {
    Area::read(s).unwrap()
}
fn filter(b: &mut Book, a: &str, column: Option<u32>, keep: Option<&[&str]>, hidden: &[(u32, u32)]) -> Result<Changed, Refused> {
    let keep = keep.map(|t| Keep { texts: t.iter().map(|s| s.to_string()).collect(), blank: false, days: Vec::new() });
    b.filter(&Filter { sheet: 0, area: area(a), column, keep, hidden: hidden.to_vec() }, NOW)
}

#[test]
fn rows_are_hidden_as_excel_writes_it_and_come_back() {
    let bytes = book(&[("S", &ROWS.replace(" hidden=\"1\"", ""))], &[], "");
    let mut b = Book::open(bytes.clone()).unwrap();
    // rows 3 and 4 hidden, of which 4 has no cells
    let c = filter(&mut b, "A1:B5", Some(0), Some(&["pear", "a<\"b\""]), &[(2, 4)]).unwrap();
    assert!(c.file.is_some() && c.undo && c.unsaved);
    // what counts the rows that are seen, and what counts all
    assert_eq!((value(&b, 0, "B8"), value(&b, 0, "C8")), (number(30.0), number(45.0)));
    let new = b.save().unwrap();
    has(&new, SHEET, &["<sheetPr filterMode=\"1\"/>", "<row r=\"2\" ht=\"30\">", "<row r=\"3\" hidden=\"1\">", "<row r=\"4\" hidden=\"1\"/>",
        "</sheetData><autoFilter ref=\"A1:B5\"><filterColumn colId=\"0\"><filters><filter val=\"pear\"/><filter val=\"a&lt;&quot;b&quot;\"/></filters></filterColumn></autoFilter>"]);
    has(&new, "xl/workbook.xml", &["<definedName name=\"_xlnm._FilterDatabase\" localSheetId=\"0\" hidden=\"1\">'S'!$A$1:$B$5</definedName>"]);
    // another column too, with days; the first stays
    let keep = Keep { texts: vec![], blank: true, days: vec![(2026, 1, 9)] };
    b.filter(&Filter { sheet: 0, area: area("A1:B5"), column: Some(1), keep: Some(keep), hidden: vec![(1, 4)] }, NOW).unwrap();
    has(&b.save().unwrap(), SHEET, &["</filterColumn><filterColumn colId=\"1\"><filters blank=\"1\"><dateGroupItem year=\"2026\" month=\"1\" day=\"9\" dateTimeGrouping=\"day\"/></filters></filterColumn></autoFilter>"]);
    assert_eq!(b.to_filter(0, area("B3"), 1).unwrap(), area("A1:B5"));
    // elsewhere, while this one is on
    assert!(b.to_filter(0, area("D9"), 3).unwrap_err().0.contains("Other cells"));
    assert!(filter(&mut b, "A2:B5", Some(0), None, &[]).unwrap_err().0.contains("Other cells"));
    // all shown again: nothing is hidden or on, and a cell can still be typed in
    filter(&mut b, "A1:B5", None, None, &[]).unwrap();
    let all = file(&b.save().unwrap(), SHEET);
    assert!(all.contains("<autoFilter ref=\"A1:B5\"></autoFilter>") && !all.contains("hidden") && !all.contains("filterMode"), "{all}");
    set(&mut b, 0, &[("B2", "1")]).unwrap();
    assert_eq!(value(&b, 0, "B8"), number(16.0));
    for _ in 0..4 {
        b.undo();
    }
    assert!(!b.unsaved() && value(&b, 0, "B8") == number(45.0) && file(&b.save().unwrap(), SHEET) == file(&bytes, SHEET));
}

#[test]
fn a_table_is_filtered_in_its_own_file() {
    let rels = format!(r#"<Relationships><Relationship Id="t" Type="{OF}/table" Target="../tables/table1.xml"/></Relationships>"#);
    let table = r#"<table name="T1" displayName="T1" ref="A1:B5" totalsRowCount="1"><autoFilter ref="A1:B4"><filterColumn colId="0" hiddenButton="1"/><filterColumn colId="1"><top10 val="3"/></filterColumn></autoFilter><tableColumns><tableColumn name="Name"/><tableColumn name="Cost"/></tableColumns></table>"#;
    let mut b = Book::open(book(&[("S", ROWS)], &[("xl/worksheets/_rels/sheet1.xml.rels", &rels), ("xl/tables/table1.xml", table)], "")).unwrap();
    assert_eq!(b.to_filter(0, area("A3"), 0).unwrap(), area("A1:B4"));
    filter(&mut b, "A1:B4", Some(0), Some(&["pear"]), &[(2, 3)]).unwrap();
    // what is not known here stays, and how a button looks
    has(&b.save().unwrap(), "xl/tables/table1.xml", &[r#"<autoFilter ref="A1:B4"><filterColumn colId="0" hiddenButton="1"><filters><filter val="pear"/></filters></filterColumn><filterColumn colId="1"><top10 val="3"/></filterColumn></autoFilter><tableColumns>"#]);
    filter(&mut b, "A1:B4", None, None, &[]).unwrap();
    has(&b.save().unwrap(), "xl/tables/table1.xml", &[r#"<autoFilter ref="A1:B4"><filterColumn colId="0" hiddenButton="1"/></autoFilter>"#]);
    assert!(!file(&b.save().unwrap(), SHEET).contains("hidden"));
    assert!(filter(&mut b, "A1:B5", None, None, &[]).unwrap_err().0.contains("past a table"));
}

#[test]
fn a_filter_that_can_t_be_is_refused_and_changes_nothing() {
    let mut b = Book::open(book(&[("S", ROWS)], &[], "")).unwrap();
    // rows outside, out of order, the headings, a column beside
    for hidden in [&[(5, 6)][..], &[(3, 3), (2, 2)], &[(0, 1)], &[(3, 2)]] {
        assert!(filter(&mut b, "A1:B5", Some(0), None, hidden).is_err());
    }
    assert!(filter(&mut b, "A1:B5", Some(7), None, &[]).is_err() && filter(&mut b, "A1:B1", Some(0), None, &[]).is_err());
    let many = vec!["x"; 10_001];
    assert!(filter(&mut b, "A1:B5", Some(0), Some(&many), &[]).unwrap_err().0.contains("more values"));
    assert!(b.to_filter(0, area("H30"), 7).unwrap_err().0.contains("no rows"));
    let mut locked = Book::open(book(&[("S", &format!("{ROWS}<sheetProtection sheet=\"1\"/>"))], &[], "")).unwrap();
    assert!(filter(&mut locked, "A1:B5", Some(0), None, &[]).unwrap_err().0.contains("protected"));
    assert!(!b.unsaved() && !locked.unsaved());
}

/// SHEETS_REAL: a folder of files to try; SHEETS_OUT: where they go, for
/// another program to open
#[test]
fn real_workbooks_are_the_same_once_filtered() {
    let Ok(dir) = std::env::var("SHEETS_REAL") else { return };
    let (mut done, mut refused) = (0, std::collections::BTreeMap::<&str, usize>::new());
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        let name = f.file_name().to_string_lossy().to_string();
        let bytes = std::fs::read(f.path()).unwrap_or_default();
        let Ok(mut b) = Book::open(bytes.clone()) else { continue };
        for sheet in 0..b.sheets.len().min(3) {
            let whole = |c: u32| Area { top: 0, left: c, bottom: 1_048_575, right: c };
            let Some((a, column)) = (0..6).filter_map(|c| b.to_filter(sheet, whole(c), c).ok().map(|a| (a, c))).max_by_key(|(a, _)| a.bottom - a.top) else { continue };
            let hidden = (a.top + 1..=a.bottom).step_by(2).map(|r| (r, r)).collect();
            let keep = Some(Keep { texts: vec!["x".into()], blank: true, days: vec![] });
            match b.filter(&Filter { sheet, area: a, column: Some(column), keep, hidden }, NOW) {
                Err(e) => { println!("  {name} {sheet}: {}", e.0); *refused.entry(e.0).or_default() += 1; continue }
                Ok(c) => assert!(c.file.is_some()),
            }
            let new = b.save().unwrap_or_else(|e| panic!("{name}: {}", e.0));
            if let Ok(to) = std::env::var("SHEETS_OUT") {
                std::fs::write(std::path::Path::new(&to).join(format!("{name}~{sheet}~{}.xlsx", crate::shift::said(a))), new).unwrap();
            }
            b.undo();
            let packed = |b: Vec<u8>| crate::package::Package::open(b).unwrap().packed();
            assert!(packed(b.save().unwrap()) == packed(bytes.clone()), "{name}");
            done += 1;
        }
    }
    println!("done {done}, refused {refused:?}");
}
