use crate::shift_tests::formula;
use crate::tests::{book, number, value, NOW};
use crate::{Book, Changed, Order, Refused, Seek, Value};

fn seek(what: &str) -> Seek {
    Seek { what: what.into(), case: false, whole: false }
}
fn typed(cells: &[&str]) -> Book {
    let mut b = Book::open(book(&[("S", "<sheetData/>")], &[], "")).unwrap();
    b.set(0, &cells.iter().enumerate().map(|(r, s)| (r as u32, 0, s.to_string())).collect::<Vec<_>>(), Order::Ymd, NOW).unwrap();
    b
}
fn found(b: &Book, s: &Seek) -> Vec<u32> {
    b.find(0, s, Order::Ymd, NOW).unwrap().0.iter().map(|x| x.0 + 1).collect()
}
fn all(b: &mut Book, s: &Seek, with: &str) -> Result<(Changed, usize, usize), Refused> {
    let cells = b.find(0, s, Order::Ymd, NOW).unwrap().0;
    b.replace(0, &cells, s, with, Order::Ymd, NOW)
}
fn said(b: &Book, r: u32) -> String {
    b.said(0, r - 1, 0, Order::Ymd, NOW).text
}

#[test]
fn what_cells_hold_is_found() {
    let b = typed(&["Rent", "current rent", "rent", "12", "2026-12-24", "=SUM(A4:A4)", "'007", "STRASSE Ä", "", "İx"]);
    assert_eq!(found(&b, &seek("RENT")), [1, 2, 3]);
    assert_eq!(found(&b, &Seek { case: true, ..seek("Rent") }), [1]);
    assert_eq!(found(&b, &Seek { whole: true, ..seek("rent") }), [1, 3]);
    assert_eq!((found(&b, &seek("12")), found(&b, &seek("sum(")), found(&b, &seek("007")), found(&b, &seek("ä"))), (vec![4, 5], vec![6], vec![7], vec![8]));
    // half of a letter is none
    assert_eq!((found(&b, &seek("i")), found(&b, &seek("\u{307}x"))), (vec![], vec![]));
    assert_eq!((found(&b, &seek("İ")), found(&b, &seek("'"))), (vec![10], vec![]));
    // row by row
    let mut b = typed(&["x", "x"]);
    b.set(0, &[(0, 2, "x".into())], Order::Ymd, NOW).unwrap();
    assert_eq!(b.find(0, &seek("x"), Order::Ymd, NOW).unwrap(), (vec![(0, 0), (0, 2), (1, 0)], false));
}

#[test]
fn what_is_replaced_is_typed_anew() {
    let mut b = typed(&["Item 12", "2026-12-24", "=A1&\"x\"", "'012", "a'b", "aXbXc", "7", "Item"]);
    let (c, n, left) = all(&mut b, &seek("item "), "").unwrap();
    // as in Excel, a number that is left is one
    assert_eq!((n, left, c.undo, value(&b, 0, "A1")), (1, 0, true, number(12.0)));
    all(&mut b, &seek("2026"), "2027").unwrap();
    assert_eq!((said(&b, 2), matches!(value(&b, 0, "A2"), Value::Number(_))), ("2027-12-24".into(), true));
    all(&mut b, &seek("a1"), "A7").unwrap();
    assert_eq!((formula(&b, 0, "A3"), value(&b, 0, "A3")), ("A7&\"x\"".into(), Value::Text("7x".into())));
    // words that look like a number stay words, and a sign in front stays
    all(&mut b, &seek("12"), "34").unwrap();
    assert_eq!((value(&b, 0, "A4"), value(&b, 0, "A1")), (Value::Text("034".into()), number(34.0)));
    all(&mut b, &Seek { case: true, ..seek("a") }, "").unwrap();
    assert_eq!((value(&b, 0, "A5"), value(&b, 0, "A6")), (Value::Text("'b".into()), Value::Text("XbXc".into())));
    all(&mut b, &seek("x"), "xx").unwrap();
    assert_eq!(value(&b, 0, "A6"), Value::Text("xxbxxc".into()));
    all(&mut b, &Seek { whole: true, ..seek("item") }, "").unwrap();
    assert_eq!(value(&b, 0, "A8"), Value::Empty);
    // one step each
    let mut last = b.undo();
    assert_eq!(value(&b, 0, "A8"), Value::Text("Item".into()));
    for _ in 0..7 { last = b.undo(); }
    assert!(!last.undo && !last.unsaved && value(&b, 0, "A1") == Value::Empty);
}

#[test]
fn what_can_t_be_replaced_stays_and_is_counted() {
    let s = r#"<sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>old</t></is></c><c r="B1" t="inlineStr"><is><t>old</t></is></c></row></sheetData><pivotTableDefinition/>"#;
    let locked = format!("{}<sheetProtection sheet=\"1\"/>", s.replace("<pivotTableDefinition/>", ""));
    let mut b = Book::open(book(&[("S", &locked)], &[], "")).unwrap();
    let (c, n, left) = all(&mut b, &seek("old"), "new").unwrap();
    assert_eq!((c.at, n, left), (None, 0, 2));
    // a formula that would not be one refuses all
    let mut b = typed(&["2", "=SUM(A1)", "SUM("]);
    assert!(all(&mut b, &seek("sum("), "((").is_err());
    assert_eq!((said(&b, 2), said(&b, 3)), ("=SUM(A1)".into(), "SUM(".into()));
    // nothing to look for, too much of it, no such sheet, cells that hold it no more
    for w in ["".to_string(), "x".repeat(256)] {
        assert!(b.find(0, &seek(&w), Order::Ymd, NOW).is_err() && b.replace(0, &[(0, 0)], &seek(&w), "", Order::Ymd, NOW).is_err());
    }
    assert!(b.find(9, &seek("x"), Order::Ymd, NOW).is_err());
    let (c, n, left) = b.replace(0, &[(0, 0), (70, 7), (u32::MAX, u32::MAX)], &seek("zebra"), "x", Order::Ymd, NOW).unwrap();
    assert_eq!((c.at, n, left), (None, 0, 0));
    assert!(b.replace(9, &[(0, 0)], &seek("x"), "y", Order::Ymd, NOW).is_ok_and(|x| x.1 == 0));
    // a cell holds so much and no more
    let mut b = typed(&[&"a".repeat(30_000)]);
    assert!(all(&mut b, &seek("a"), "bb").unwrap_err().0.contains("32,767"));
}
