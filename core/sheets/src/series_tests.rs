use crate::formula::Area;
use crate::shift_tests::formula;
use crate::tests::{book, number, value, NOW};
use crate::{Book, Changed, Order, Refused, Value};

fn empty() -> Book {
    Book::open(book(&[("S", "<sheetData/>")], &[], "")).unwrap()
}
fn typed(b: &mut Book, cells: &[(u32, u32, &str)]) {
    b.set(0, &cells.iter().map(|(r, c, s)| (*r, *c, s.to_string())).collect::<Vec<_>>(), Order::Ymd, NOW).unwrap();
}
fn area(s: &str) -> Area {
    Area::read(s).unwrap()
}
fn drawn(b: &mut Book, from: &str, to: &str, other: bool) -> Result<Changed, Refused> {
    b.series(0, area(from), Some(area(to)), other, NOW).map(|x| x.0)
}
fn said(b: &Book, r: u32, c: u32) -> String {
    b.said(0, r, c, Order::Ymd, NOW).text
}
/// What a column that begins so goes on with
fn down(began: &[&str], more: u32, other: bool) -> Vec<String> {
    let mut b = empty();
    let n = began.len() as u32;
    typed(&mut b, &began.iter().enumerate().map(|(r, s)| (r as u32, 0, *s)).collect::<Vec<_>>());
    drawn(&mut b, &format!("A1:A{n}"), &format!("A1:A{}", n + more), other).unwrap();
    (n..n + more).map(|r| said(&b, r, 0)).collect()
}
/// and with what before it, from the nearest on
fn up(began: &[&str], more: u32) -> Vec<String> {
    let mut b = empty();
    let n = began.len() as u32;
    typed(&mut b, &began.iter().enumerate().map(|(r, s)| (more + r as u32, 0, *s)).collect::<Vec<_>>());
    drawn(&mut b, &format!("A{}:A{}", more + 1, more + n), &format!("A1:A{}", more + n), false).unwrap();
    (0..more).rev().map(|r| said(&b, r, 0)).collect()
}

#[test]
fn numbers_go_on_as_they_began() {
    assert_eq!(down(&["1", "2"], 3, false), ["3", "4", "5"]);
    assert_eq!(down(&["0.1", "0.2"], 3, false), ["0.3", "0.4", "0.5"]);
    assert_eq!(down(&["10", "7.5"], 5, false), ["5", "2.5", "0", "-2.5", "-5"]);
    assert_eq!(up(&["1", "2"], 3), ["0", "-1", "-2"]);
    // uneven ones go on along the line nearest to them: 1, 2, 4
    assert_eq!(down(&["1", "2", "4"], 2, false), ["5.33333333333333", "6.83333333333333"]);
    // one alone stays, or counts with Ctrl; several with Ctrl stay
    assert_eq!((down(&["5"], 2, false), down(&["5"], 2, true), down(&["1", "2"], 3, true)), (vec!["5".into(); 2], vec!["6".into(), "7".into()], vec!["1".into(), "2".into(), "1".into()]));
    // no digits that nobody typed, however far
    let far = down(&["0.1", "0.2"], 5000, false);
    assert!(far.iter().all(|s| s.len() <= 5), "{:?}", far.iter().find(|s| s.len() > 5));
    assert_eq!(far[4997], "500");
}

#[test]
fn days_months_and_times_go_on() {
    assert_eq!(down(&["2026-12-30"], 3, false), ["2026-12-31", "2027-01-01", "2027-01-02"]);
    assert_eq!(down(&["2026-12-30"], 2, true), ["2026-12-30", "2026-12-30"]);
    assert_eq!(down(&["2026-12-01", "2026-12-08"], 2, false), ["2026-12-15", "2026-12-22"]);
    assert_eq!(down(&["2026-11-15", "2026-12-15"], 3, false), ["2027-01-15", "2027-02-15", "2027-03-15"]);
    // the last of each month, and the 30th where there is one
    assert_eq!(down(&["2027-01-31", "2027-02-28"], 3, false), ["2027-03-31", "2027-04-30", "2027-05-31"]);
    assert_eq!(down(&["2026-11-30", "2027-01-30"], 1, false), ["2027-03-30"]);
    assert_eq!(down(&["2024-02-29", "2025-02-28"], 3, false), ["2026-02-28", "2027-02-28", "2028-02-29"]);
    assert_eq!(up(&["2027-01-15", "2027-02-15"], 2), ["2026-12-15", "2026-11-15"]);
    assert_eq!(down(&["22:00"], 1, false), ["23:00"]);
    let quarters = down(&["08:00", "08:15"], 40, false);
    assert_eq!((&*quarters[0], &*quarters[39]), ("08:30", "18:15"));
}

#[test]
fn days_go_on_in_a_file_that_counts_from_1904() {
    let mut b = empty();
    b.from_1904 = true;
    typed(&mut b, &[(0, 0, "2027-01-31"), (1, 0, "2027-02-28")]);
    drawn(&mut b, "A1:A2", "A1:A4", false).unwrap();
    assert_eq!((said(&b, 2, 0), said(&b, 3, 0)), ("2027-03-31".into(), "2027-04-30".into()));
}

#[test]
fn names_and_counted_words_go_on() {
    assert_eq!(down(&["Mon"], 7, false), ["Tue", "Wed", "Thu", "Fri", "Sat", "Sun", "Mon"]);
    assert_eq!(down(&["friday"], 3, false), ["saturday", "sunday", "monday"]);
    assert_eq!(down(&["NOV"], 2, false), ["DEC", "JAN"]);
    assert_eq!(down(&["Jan", "Apr"], 3, false), ["Jul", "Oct", "Jan"]);
    assert_eq!(down(&["May", "Jun"], 1, false), ["Jul"]);
    assert_eq!(up(&["Jan"], 2), ["Dec", "Nov"]);
    assert_eq!(down(&["Item 1"], 2, false), ["Item 2", "Item 3"]);
    assert_eq!(down(&["Item 1", "Item 3"], 2, false), ["Item 5", "Item 7"]);
    assert_eq!(down(&["Room 08"], 3, false), ["Room 09", "Room 10", "Room 11"]);
    assert_eq!(down(&["'008"], 2, false), ["'009", "'010"]);
    assert_eq!(up(&["Item 1"], 3), ["Item 0", "Item 1", "Item 2"]);
    assert_eq!(down(&["1st"], 3, false), ["2nd", "3rd", "4th"]);
    assert_eq!(down(&["10th place"], 3, false), ["11th place", "12th place", "13th place"]);
    assert_eq!(down(&["2 rooms"], 1, false), ["3 rooms"]);
    assert_eq!(down(&["Q3"], 3, false), ["Q4", "Q1", "Q2"]);
    // what only looks like one stays
    assert_eq!(down(&["Month"], 1, false), ["Month"]);
    assert_eq!(down(&["4x4 car"], 1, false), ["4x4 car"]);
    assert_eq!(down(&["Item 1"], 1, true), ["Item 1"]);
    assert_eq!(down(&["Card 1234567890123456"], 1, false), ["Card 1234567890123456"]);
}

#[test]
fn each_part_goes_on_by_itself_and_the_rest_again_and_again() {
    assert_eq!(down(&["1", "2", "Mon", "x"], 8, false), ["3", "4", "Tue", "x", "5", "6", "Wed", "x"]);
    assert_eq!(down(&["Item 1", "Monday"], 4, false), ["Item 2", "Tuesday", "Item 3", "Wednesday"]);
    assert_eq!(down(&["TRUE", ""], 3, false), ["TRUE", "", "TRUE"]);
}

#[test]
fn formulas_mean_the_cells_beside_them_and_looks_go_along() {
    let s = r##"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1" s="1"><f>A1*2</f><v>2</v></c></row><row r="2"><c r="A2"><v>5</v></c></row><row r="3"><c r="A3"><v>7</v></c></row><row r="5"><c r="A5"><v>9</v></c></row></sheetData>"##;
    let mut b = Book::open(book(&[("S", s)], &[], "")).unwrap();
    // pressed twice: as far down as the cells beside it, up to the first gap
    let (c, all) = b.series(0, area("B1:B1"), None, false, NOW).unwrap();
    assert_eq!((all, c.at, c.undo), (area("B1:B3"), Some((0, 1, 1)), true));
    assert_eq!((formula(&b, 0, "B3"), value(&b, 0, "B3"), value(&b, 0, "B4")), ("A3*2".into(), number(14.0), Value::Empty));
    assert_eq!(b.said(0, 2, 1, Order::Ymd, NOW).style, 1);
    assert!(!b.undo().unsaved);
    // to the right, and refused where it would need cells that are not there
    drawn(&mut b, "B1:B1", "B1:D1", false).unwrap();
    assert_eq!((formula(&b, 0, "D1"), value(&b, 0, "D1")), ("C1*2".into(), number(8.0)));
    assert!(drawn(&mut b, "B1:B1", "A1:B1", false).unwrap_err().0.contains("past the edge"));
    // nothing beside it: nothing is done
    let (c, all) = b.series(0, area("H9:H9"), None, false, NOW).unwrap();
    assert_eq!((all, c.at), (area("H9:H9"), None));
}

#[test]
fn rows_a_filter_hides_are_passed_over() {
    let s = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row><row r="2"><c r="A2"><v>2</v></c></row><row r="3" hidden="1"><c r="A3"><v>70</v></c></row><row r="4"><c r="A4"><v>80</v></c></row><row r="5"><c r="A5"><v>90</v></c></row></sheetData>"#;
    let filter = r#"<autoFilter ref="A1:A5"><filterColumn colId="0"><filters><filter val="1"/></filters></filterColumn></autoFilter>"#;
    let of = |b: &Book| (3..=5).map(|r| value(b, 0, &format!("A{r}"))).collect::<Vec<_>>();
    let mut b = Book::open(book(&[("S", &format!("{s}{filter}"))], &[], "")).unwrap();
    drawn(&mut b, "A1:A2", "A1:A5", false).unwrap();
    assert_eq!(of(&b), [70.0, 3.0, 4.0].map(number));
    b.undo();
    b.fill(0, area("A1:A5"), false, NOW).unwrap();
    assert_eq!((value(&b, 0, "A2"), of(&b)), (number(1.0), [70.0, 1.0, 1.0].map(number).to_vec()));
    // one hidden by hand is a row like any other, as in Excel
    let mut b = Book::open(book(&[("S", s)], &[], "")).unwrap();
    drawn(&mut b, "A1:A2", "A1:A5", false).unwrap();
    assert_eq!(of(&b), [3.0, 4.0, 5.0].map(number));
}

#[test]
fn what_can_t_be_drawn_on_is_refused_and_changes_nothing() {
    let mut b = empty();
    typed(&mut b, &[(4, 4, "1"), (5, 4, "2")]);
    // it reaches further one way, and holds what it goes on from
    for to in ["E5:F9", "D4:E6", "E6:E9", "E5:E5", "A1:B2"] {
        assert!(drawn(&mut b, "E5:E6", to, false).is_err(), "{to}");
    }
    assert!(drawn(&mut b, "E5:E6", "E5:E1048576", false).unwrap_err().0.contains("more cells"));
    assert!(b.series(7, area("A1:A1"), None, false, NOW).is_err());
    assert_eq!(drawn(&mut b, "E5:E6", "E5:E6", false).unwrap().at, None);
    let locked = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData><sheetProtection sheet="1"/>"#;
    let mut b = Book::open(book(&[("S", locked)], &[], "")).unwrap();
    assert!(drawn(&mut b, "A1:A1", "A1:A3", false).is_err());
    // of cells joined to one only the first holds anything
    let one = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="A2:A3"/></mergeCells>"#;
    let mut b = Book::open(book(&[("S", one)], &[], "")).unwrap();
    drawn(&mut b, "A1:A1", "A1:A4", false).unwrap();
    assert_eq!([2, 3, 4].map(|r| value(&b, 0, &format!("A{r}"))), [number(1.0), Value::Empty, number(1.0)]);
}

#[test]
fn a_function_not_known_here_and_a_hostile_text_are_no_danger() {
    let s = r#"<sheetData><row r="1"><c r="A1"><f>STRANGE(B1)</f><v>4</v></c></row></sheetData>"#;
    let mut b = Book::open(book(&[("S", s)], &[], "")).unwrap();
    // of other cells it is another result, which nobody knows
    let c = drawn(&mut b, "A1:A1", "A1:A2", false).unwrap();
    assert_eq!((c.stale, value(&b, 0, "A2")), (1, Value::Empty));
    for t in ["'9999999999999999999999", "'999999999999999", "'é9", "'9é", "'٣", "'-", "'th", "'0", "'1e999", "'Q9"] {
        assert_eq!((down(&[t], 3, false).len(), down(&[t, t], 3, false).len(), up(&[t], 3).len()), (3, 3, 3));
    }
    down(&["1e308", "-1e308"], 9, false);
    down(&["'0", "'999999999999999"], 90_000, false);
}
