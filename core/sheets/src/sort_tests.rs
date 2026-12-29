use crate::formula::Area;
use crate::shift_tests::{file, formula, has, OF, SHEET};
use crate::tests::{book, number, set, value, NOW};
use crate::{Book, Changed, Refused, Value};

fn list() -> Vec<u8> {
    let s = r##"<sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>Name</t></is></c><c r="B1" t="inlineStr"><is><t>Cost</t></is></c><c r="C1" t="inlineStr"><is><t>Twice</t></is></c><c r="E1"/><c r="F1"><v>1</v></c></row>
<row r="2" ht="40" customHeight="1"><c r="A2" t="inlineStr"><is><t>pear</t></is></c><c r="B2" s="1"><v>30</v></c><c r="C2"><f>B2*2+$F$1</f><v>61</v></c></row>
<row r="3"><c r="A3" t="inlineStr"><is><t>Apple</t></is></c><c r="B3"><v>10</v></c><c r="C3"><f>B3*2+$F$1</f><v>21</v></c></row>
<row r="4"><c r="A4" t="inlineStr"><is><t>fig</t></is></c><c r="B4"><v>20</v></c><c r="C4"><f>B4*2+T!B4+S!B4</f><v>61</v></c></row></sheetData>"##;
    let t = r#"<sheetData><row r="1"><c r="A1"><f>S!B2</f><v>30</v></c><c r="B1"><f>SUM(S!B2:B4)</f><v>60</v></c></row><row r="4"><c r="B4"><v>1</v></c></row></sheetData>"#;
    book(&[("S", s), ("T", t)], &[], "")
}
/// The files in it, whatever the zip around them says
fn inside(b: &[u8]) -> Vec<(String, String)> {
    let p = crate::package::Package::open(b.to_vec()).unwrap();
    p.names().into_iter().map(|n| { let text = p.text(&n).unwrap(); (n, text) }).collect()
}
fn sort(b: &mut Book, area: &str, column: u32, down: bool) -> Result<Changed, Refused> {
    b.sort(0, Area::read(area).unwrap(), column, down, NOW)
}
fn column(b: &Book, c: &str, rows: std::ops::RangeInclusive<u32>) -> Vec<Value> {
    rows.map(|r| value(b, 0, &format!("{c}{r}"))).collect()
}

#[test]
fn rows_are_sorted_with_their_formulas_as_in_excel() {
    let mut b = Book::open(list()).unwrap();
    let block = b.block(0, 2, 1).unwrap();
    assert_eq!((block.area, block.heads), (Area::read("A1:C4").unwrap(), 1));
    let c = sort(&mut b, "A2:C4", 1, false).unwrap();
    assert!(c.undo && c.at == Some((0, 1, 0)) && c.stale == 0);
    assert_eq!(column(&b, "A", 2..=4), ["Apple", "fig", "pear"].map(|s| Value::Text(s.into())));
    // a formula goes with its row; one that names a sheet goes on meaning that cell
    assert_eq!((formula(&b, 0, "C2"), formula(&b, 0, "C3"), formula(&b, 0, "C4")), ("B2*2+$F$1".into(), "B3*2+T!B4+S!B4".into(), "B4*2+$F$1".into()));
    assert_eq!(column(&b, "C", 2..=4), [21.0, 71.0, 61.0].map(number));
    // those elsewhere mean the place they name, and what is there now
    assert_eq!((formula(&b, 1, "A1"), value(&b, 1, "A1"), value(&b, 1, "B1")), ("S!B2".into(), number(10.0), number(60.0)));
    // the look goes along, the height of the row stays
    let new = b.save().unwrap();
    has(&new, SHEET, &[r#"<row r="2" ht="40" customHeight="1">"#, r#"<c r="B4" s="1"><v>30</v></c>"#, r#"<c r="B2"><v>10</v></c>"#]);
    assert_eq!((b.undo().unsaved, inside(&b.save().unwrap())), (false, inside(&list())));
    b.redo();
    assert_eq!(b.save().unwrap(), new);
}

#[test]
fn the_order_is_excels_and_what_is_alike_stays_in_place() {
    let mut b = Book::open(book(&[("S", "<sheetData/>")], &[], "")).unwrap();
    let all = ["b", "", "TRUE", "10", "#N/A", "co-op", "-2", "FALSE", "Émile", "coop", "'10", "apple", "B", "eve", "_x", "", "coat", "zebra", "3"];
    let cells: Vec<(u32, u32, String)> = all.iter().enumerate().flat_map(|(r, s)| [(r as u32, 0, s.to_string()), (r as u32, 1, r.to_string())]).collect();
    b.set(0, &cells, crate::Order::Mdy, NOW).unwrap();
    let shown = |b: &Book| -> Vec<&str> { (1..=19).map(|r| match value(b, 0, &format!("B{r}")) { Value::Number(n) => all[n as usize], v => panic!("{v:?}") }).collect() };
    sort(&mut b, "A1:B19", 0, false).unwrap();
    assert_eq!(shown(&b), ["-2", "3", "10", "_x", "'10", "apple", "b", "B", "coat", "coop", "co-op", "Émile", "eve", "zebra", "FALSE", "TRUE", "#N/A", "", ""]);
    sort(&mut b, "A1:B19", 0, true).unwrap();
    // what is empty is last either way
    assert_eq!(shown(&b), ["#N/A", "TRUE", "FALSE", "zebra", "eve", "Émile", "co-op", "coop", "coat", "b", "B", "apple", "'10", "_x", "10", "3", "-2", "", ""]);
}

#[test]
fn hidden_rows_stay_and_a_table_is_sorted_within_itself() {
    let s = r#"<sheetData><row r="1"><c r="A1"><v>4</v></c></row><row r="2" hidden="1"><c r="A2"><v>1</v></c></row><row r="3"><c r="A3"><v>3</v></c></row><row r="4"><c r="A4"><v>2</v></c></row></sheetData>"#;
    let mut b = Book::open(book(&[("S", s)], &[], "")).unwrap();
    assert_eq!(b.block(0, 0, 0).unwrap().heads, 0);
    sort(&mut b, "A1:A4", 0, false).unwrap();
    assert_eq!(column(&b, "A", 1..=4), [2.0, 1.0, 3.0, 4.0].map(number));
    let rels = format!(r#"<Relationships><Relationship Id="t" Type="{OF}/table" Target="../tables/table1.xml"/></Relationships>"#);
    let table = r#"<table name="T1" displayName="T1" ref="A1:A4" totalsRowCount="1"><tableColumns><tableColumn name="a"/></tableColumns></table>"#;
    let mut b = Book::open(book(&[("S", s)], &[("xl/worksheets/_rels/sheet1.xml.rels", &rels), ("xl/tables/table1.xml", table)], "")).unwrap();
    let block = b.block(0, 2, 0).unwrap();
    assert_eq!((block.area, block.heads), (Area::read("A1:A3").unwrap(), 1));
    assert!(sort(&mut b, "A1:A4", 0, false).unwrap_err().0.contains("past a table") && sort(&mut b, "A2:A3", 0, false).is_ok());
}

#[test]
fn the_rows_meant_are_whole_and_without_their_headings() {
    let s = r#"<sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Plan</t></is></c></row>
<row r="3"><c r="A3" t="inlineStr"><is><t>Name</t></is></c><c r="B3" t="inlineStr"><is><t>Cost</t></is></c></row>
<row r="4"><c r="A4" t="inlineStr"><is><t>b</t></is></c><c r="B4"><v>1</v></c></row><row r="5"><c r="B5"><v>2</v></c><c r="C5"><v>9</v></c></row><row r="6"><c r="A6" t="inlineStr"><is><t>a</t></is></c><c r="B6"><v>3</v></c></row>
<row r="9"><c r="B9"><v>3</v></c></row></sheetData>"#;
    let b = Book::open(book(&[("S", s)], &[], "")).unwrap();
    let meant = |chosen: &str, column| b.to_sort(0, Area::read(chosen).unwrap(), column).map(crate::shift::said).map_err(|e| e.0);
    assert_eq!((meant("B5", 1), meant("A3", 0)), (Ok("A4:C6".into()), Ok("A4:C6".into())));
    // a column chosen whole: its table, not the title above it
    assert_eq!(meant("A1:A1048576", 0), Ok("A4:C6".into()));
    // one column of some rows: the whole rows, never torn apart; the headings only where they are among them
    assert_eq!((meant("B3:B5", 1), meant("B5:B6", 1)), (Ok("A4:C5".into()), Ok("A5:C6".into())));
    for (none, c) in [("A1", 0), ("F20", 5), ("B9", 1), ("A3:A4", 0)] {
        assert!(meant(none, c).unwrap_err().contains("no rows"), "{none}");
    }
}

#[test]
fn a_function_not_known_here_goes_along_with_its_last_result() {
    let s = r#"<sheetData><row r="1"><c r="A1"><v>2</v></c><c r="B1"><f>CUBEVALUE(A1)</f><v>7</v></c></row><row r="2"><c r="A2"><v>1</v></c><c r="B2"><f>CUBEVALUE(A2)</f><v>8</v></c></row></sheetData>"#;
    let mut b = Book::open(book(&[("S", s)], &[], "")).unwrap();
    let c = sort(&mut b, "A1:B2", 0, false).unwrap();
    assert_eq!((value(&b, 0, "B1"), formula(&b, 0, "B1"), c.stale, c.kept), (number(8.0), "CUBEVALUE(A1)".into(), 2, 2));
    // by such results nothing is sorted: they may be out of date
    assert!(sort(&mut b, "A1:B2", 1, false).unwrap_err().0.contains("not worked out"));
}

#[test]
fn links_and_notes_go_with_their_rows() {
    let s = r#"<sheetData><row r="1"><c r="A1"><v>2</v></c></row><row r="2"><c r="A2"><v>1</v></c></row><row r="3"><c r="A3"><f>A1*3</f><v>6</v></c></row></sheetData><hyperlinks><hyperlink ref="A1" location="T!A1"/><hyperlink ref="C1" location="T!C1"/></hyperlinks>"#;
    let rels = format!(r#"<Relationships><Relationship Id="v" Type="{OF}/vmlDrawing" Target="../drawings/v.vml"/><Relationship Id="c" Type="{OF}/comments" Target="../comments1.xml"/></Relationships>"#);
    let more = [("xl/worksheets/_rels/sheet1.xml.rels", &*rels), ("xl/comments1.xml", r#"<comments><commentList><comment ref="A2"><text><t>one</t></text></comment></commentList></comments>"#),
        ("xl/drawings/v.vml", r#"<xml xmlns:v="v" xmlns:x="x"><v:shape><x:ClientData ObjectType="Note"><x:Anchor>1, 15, 1, 2, 3, 15, 5, 16</x:Anchor><x:Row>1</x:Row><x:Column>0</x:Column></x:ClientData></v:shape></xml>"#)];
    let bytes = book(&[("S", s), ("T", "<sheetData/>")], &more, "");
    let mut b = Book::open(bytes.clone()).unwrap();
    let c = sort(&mut b, "A1:A2", 0, false).unwrap();
    assert!(c.file.is_some() && c.unsaved && c.undo);
    let new = b.save().unwrap();
    has(&new, SHEET, &[r#"<hyperlink ref="A2" location="T!A1"/><hyperlink ref="C1""#]);
    has(&new, "xl/comments1.xml", &[r#"ref="A1""#]);
    has(&new, "xl/drawings/v.vml", &["<x:Anchor>1, 15, 0, 2, 3, 15, 4, 16</x:Anchor><x:Row>0</x:Row>"]);
    assert_eq!((value(&b, 0, "A1"), value(&b, 0, "A3")), (number(1.0), number(3.0)));
    // undo: the rows and their links, in one
    let c = b.undo();
    assert!(!c.unsaved && !c.undo && c.redo);
    assert_eq!((inside(&b.save().unwrap()), value(&b, 0, "A3")), (inside(&bytes), number(6.0)));
    b.redo();
    assert_eq!(file(&b.save().unwrap(), SHEET), file(&new, SHEET));
    set(&mut b, 0, &[("A1", "7")]).unwrap();
    assert_eq!(value(&b, 0, "A3"), number(21.0));
}

#[test]
fn what_can_t_be_sorted_is_refused_and_nothing_moves() {
    let rows = r#"<row r="1"><c r="A1"><v>2</v></c></row><row r="2"><c r="A2"><v>1</v></c></row>"#;
    for (inner, says) in [
        (format!(r#"<sheetData>{rows}</sheetData><mergeCells><mergeCell ref="A2:B2"/></mergeCells>"#), "merged"),
        (format!(r#"<sheetData>{rows}</sheetData><sheetProtection sheet="1"/>"#), "protected"),
        (format!(r#"<sheetData>{rows}</sheetData><hyperlinks><hyperlink ref="A1:A2" location="S!A1"/></hyperlinks>"#), "link over several"),
        (r#"<sheetData><row r="1"><c r="A1"><v>2</v></c></row><row r="2"><c r="A2"><v>1</v></c><c r="B2"><f>A1</f><v>2</v></c></row></sheetData>"#.into(), "past the edge"),
        (r#"<sheetData><row r="1"><c r="A1"><f t="array" ref="A1:A2">C1:C2</f><v>2</v></c></row><row r="2"><c r="A2"><v>1</v></c></row></sheetData>"#.into(), "over several cells"),
    ] {
        let bytes = book(&[("S", &inner)], &[], "");
        let mut b = Book::open(bytes.clone()).unwrap();
        let why = sort(&mut b, "A1:B2", 0, false).unwrap_err().0;
        assert!(why.contains(says), "{why}");
        assert_eq!((b.unsaved(), inside(&b.save().unwrap())), (false, inside(&bytes)));
        let c = b.undo();
        assert!(!c.redo && !c.undo);
    }
}

/// SHEETS_REAL: a folder of files to try; SHEETS_OUT: where they go, for
/// another program to sort the same
#[test]
fn real_workbooks_have_the_same_rows_once_sorted() {
    let Ok(dir) = std::env::var("SHEETS_REAL") else { return };
    let (mut done, mut refused) = (0, std::collections::BTreeMap::<&str, usize>::new());
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        let name = f.file_name().to_string_lossy().to_string();
        let bytes = std::fs::read(f.path()).unwrap_or_default();
        let Ok(first) = Book::open(bytes.clone()) else { continue };
        for sheet in 0..first.sheets.len().min(3) {
            // the largest block that starts in one of the first columns
            let whole = |c: u32| Area { top: 0, left: c, bottom: 1_048_575, right: c };
            let Some((a, column)) = (0..6).filter_map(|c| first.to_sort(sheet, whole(c), c).ok().map(|a| (a, c))).max_by_key(|(a, _)| a.bottom - a.top) else { continue };
            for (column, down) in [(column, false), (a.right, true)] {
                let mut b = Book::open(bytes.clone()).unwrap();
                if let Err(e) = b.sort(sheet, a, column, down, NOW) {
                    *refused.entry(e.0).or_default() += 1;
                    continue;
                }
                // the same rows are there, by what is typed in them
                let rows = |b: &Book| { let mut all: Vec<String> = (a.top..=a.bottom).map(|r| (a.left..=a.right).filter_map(|c| b.sheets[sheet].get(r, c).filter(|x| x.formula == 0 && x.value != Value::Empty).map(|x| format!("{c}{:?}{}", x.value, x.style))).collect()).collect(); all.sort(); all };
                assert_eq!(rows(&first), rows(&b), "{name}");
                let new = b.save().unwrap_or_else(|e| panic!("{name}: {}", e.0));
                if let Ok(to) = std::env::var("SHEETS_OUT") {
                    std::fs::write(std::path::Path::new(&to).join(format!("{name}~{sheet}~{}~{column}~{down}.xlsx", crate::shift::said(a))), new).unwrap();
                }
                b.undo();
                let packed = |b: Vec<u8>| crate::package::Package::open(b).unwrap().packed();
                assert!(packed(b.save().unwrap()) == packed(bytes.clone()), "{name}");
                done += 1;
            }
        }
    }
    println!("done {done}, refused {refused:?}");
}
