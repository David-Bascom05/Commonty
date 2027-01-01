use crate::shift_tests::{file, has, SHEET};
use crate::size::Size;
use crate::tests::{book, number, value, NOW};
use crate::{Book, Changed, Refused};

const DATA: &str = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row><row r="2" ht="30" customHeight="1" s="0"><c r="A2"><v>2</v></c></row><row r="5"><c r="A5"><f>SUBTOTAL(109,A1:A4)</f><v>3</v></c></row></sheetData>"#;
fn size(b: &mut Book, columns: bool, sizes: &[(u32, u32, Option<f64>)], hidden: Option<bool>) -> Result<Changed, Refused> {
    b.size(&Size { sheet: 0, columns, sizes: sizes.to_vec(), hidden }, NOW)
}

#[test]
fn a_column_is_as_wide_as_said_and_the_others_stay() {
    let bytes = book(&[("S", &format!("<cols><col min=\"2\" max=\"5\" width=\"20\" style=\"1\" bestFit=\"1\"/></cols>{DATA}"))], &[], "");
    let mut b = Book::open(bytes.clone()).unwrap();
    let c = size(&mut b, true, &[(0, 0, Some(70.0)), (3, 3, Some(35.5))], None).unwrap();
    assert!(c.file.is_some() && c.undo && c.at == Some((0, 0, 0)));
    has(&b.save().unwrap(), SHEET, &[r#"<cols><col min="1" max="1" width="10" customWidth="1"/><col min="2" max="3" width="20" style="1" bestFit="1"/><col min="4" max="4" width="5.0714" style="1" customWidth="1"/><col min="5" max="5" width="20" style="1" bestFit="1"/></cols><sheetData>"#]);
    size(&mut b, true, &[(2, 6, None)], Some(true)).unwrap();
    has(&b.save().unwrap(), SHEET, &[r#"<col min="3" max="3" width="20" style="1" bestFit="1" hidden="1"/>"#, r#"<col min="6" max="7" hidden="1" width="9.140625"/></cols>"#]);
    size(&mut b, true, &[(0, 16_383, None)], Some(false)).unwrap();
    assert!(!file(&b.save().unwrap(), SHEET).contains("hidden"));
    for _ in 0..3 {
        b.undo();
    }
    assert!(!b.unsaved() && file(&b.save().unwrap(), SHEET) == file(&bytes, SHEET));
    // a sheet that lists none
    let mut b = Book::open(book(&[("S", "<sheetData/>")], &[], "")).unwrap();
    size(&mut b, true, &[(1, 1, Some(9_999.0))], None).unwrap();
    has(&b.save().unwrap(), SHEET, &[r#"<cols><col min="2" max="2" width="255" customWidth="1"/></cols><sheetData/>"#]);
}

#[test]
fn a_row_is_as_high_as_said_or_as_what_is_in_it_and_is_hidden_and_shown() {
    let mut b = Book::open(book(&[("S", DATA)], &[], "")).unwrap();
    size(&mut b, false, &[(0, 0, Some(40.0)), (2, 3, Some(40.0))], None).unwrap();
    has(&b.save().unwrap(), SHEET, &[r#"<row r="1" ht="30" customHeight="1">"#, r#"</row><row r="3" ht="30" customHeight="1"/><row r="4" ht="30" customHeight="1"/><row r="5">"#]);
    size(&mut b, false, &[(0, 3, None)], None).unwrap();
    has(&b.save().unwrap(), SHEET, &[r#"<row r="1"><c"#, r#"<row r="2" s="0"><c"#, r#"<row r="3"/>"#]);
    // what counts the rows that are seen goes with it
    size(&mut b, false, &[(1, 1, None)], Some(true)).unwrap();
    assert_eq!(value(&b, 0, "A5"), number(1.0));
    size(&mut b, false, &[(0, 9, None)], Some(false)).unwrap();
    assert_eq!(value(&b, 0, "A5"), number(3.0));
    let new = file(&b.save().unwrap(), SHEET);
    assert!(!new.contains("hidden") && !new.contains(r#"r="6""#), "{new}");
    // a sheet without a cell
    let mut b = Book::open(book(&[("S", "<sheetData/>")], &[], "")).unwrap();
    size(&mut b, false, &[(1, 1, Some(9_999.0))], None).unwrap();
    has(&b.save().unwrap(), SHEET, &[r#"<sheetData><row r="2" ht="409.5" customHeight="1"/></sheetData>"#]);
}

#[test]
fn a_size_that_can_t_be_is_refused_and_changes_nothing() {
    let mut b = Book::open(book(&[("S", DATA)], &[], "")).unwrap();
    for (columns, sizes) in [(true, &[(0, 16_384, Some(9.0))][..]), (true, &[(0, 0, None)]), (true, &[]), (true, &[(1, 0, Some(1.0))]), (true, &[(0, 2, Some(1.0)), (2, 3, Some(1.0))]), (true, &[(0, 0, Some(f64::NAN))]), (false, &[(0, 0, Some(-1.0))]), (false, &[(0, 100_000, Some(9.0))])] {
        assert!(size(&mut b, columns, sizes, None).is_err(), "{sizes:?}");
    }
    let mut locked = Book::open(book(&[("S", &format!("{DATA}<sheetProtection sheet=\"1\"/>"))], &[], "")).unwrap();
    assert!(size(&mut locked, true, &[(0, 0, Some(9.0))], None).unwrap_err().0.contains("protected"));
    assert!(!b.unsaved() && !locked.unsaved());
}

#[test]
fn rows_a_filter_hides_stay_hidden() {
    let data = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row><row r="2" hidden="1"><c r="A2"><v>2</v></c></row><row r="3"><c r="A3"><v>3</v></c></row><row r="4" hidden="1"/></sheetData><autoFilter ref="A1:A3"><filterColumn colId="0"><filters><filter val="3"/></filters></filterColumn></autoFilter>"#;
    let mut b = Book::open(book(&[("S", data)], &[], "")).unwrap();
    assert!(size(&mut b, false, &[(0, 2, None)], Some(false)).unwrap_err().0.contains("filter"));
    size(&mut b, false, &[(0, 3, Some(40.0))], None).unwrap();
    has(&b.save().unwrap(), SHEET, &[r#"<row r="2" hidden="1">"#, r#"<row r="3" ht="30" customHeight="1">"#, r#"<row r="4" ht="30" customHeight="1"/>"#]);
}

/// SHEETS_REAL: a folder of files to try; SHEETS_OUT: where they go, for
/// another program to open
#[test]
fn real_workbooks_are_the_same_with_other_widths() {
    let Ok(dir) = std::env::var("SHEETS_REAL") else { return };
    let (mut done, mut refused) = (0, std::collections::BTreeMap::<&str, usize>::new());
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        let name = f.file_name().to_string_lossy().to_string();
        let bytes = std::fs::read(f.path()).unwrap_or_default();
        let Ok(mut b) = Book::open(bytes.clone()) else { continue };
        for sheet in 0..b.sheets.len().min(3) {
            let mut all = |columns, sizes: &[(u32, u32, Option<f64>)], hidden| b.size(&Size { sheet, columns, sizes: sizes.to_vec(), hidden }, NOW).map(|_| ());
            // the second column wide, the third hidden, the second row high, the fourth hidden
            let did = all(true, &[(1, 1, Some(145.0))], None).and_then(|()| all(true, &[(2, 2, None)], Some(true))).and_then(|()| all(false, &[(1, 1, Some(60.0))], None)).and_then(|()| all(false, &[(3, 3, None)], Some(true)));
            if let Err(e) = did {
                *refused.entry(e.0).or_default() += 1;
                while b.unsaved() { b.undo(); }
                continue;
            }
            let new = b.save().unwrap_or_else(|e| panic!("{name}: {}", e.0));
            if let Ok(to) = std::env::var("SHEETS_OUT") {
                std::fs::write(std::path::Path::new(&to).join(format!("{name}~{sheet}.xlsx")), new).unwrap();
            }
            for _ in 0..4 { b.undo(); }
            let packed = |b: Vec<u8>| crate::package::Package::open(b).unwrap().packed();
            assert!(packed(b.save().unwrap()) == packed(bytes.clone()), "{name}");
            done += 1;
        }
    }
    println!("done {done}, refused {refused:?}");
}
