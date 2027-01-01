use crate::shift_tests::has;
use crate::tests::{book, budget, converted, file, set, value, NOW};
use crate::{Area, Book, Borders, Changed, Line, Look, Refused};

const SHEET: &str = "xl/worksheets/sheet1.xml";
const STYLES: &str = "xl/styles.xml";
const MAIN: &str = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main""#;

fn lines(b: &mut Book, at: &str, to: Borders) -> Changed {
    b.dress(0, Area::read(at).unwrap(), Look::default(), None, Some(to), NOW).unwrap()
}
fn size(b: &mut Book, at: &str, points: f64) -> Result<Changed, Refused> {
    b.dress(0, Area::read(at).unwrap(), Look { size: Some((points * 2.0) as u16), ..Look::default() }, None, None, NOW)
}
/// left, right, top, bottom of a cell, as the file says them
fn edges(b: &Book, at: &str) -> String {
    let a = Area::read(at).unwrap();
    let e = b.styles.get(b.sheets[0].style(a.top, a.left)).edges;
    "lrtb".chars().zip(e).map(|(c, on)| if on { c } else { '-' }).collect()
}

#[test]
fn lines_go_round_what_was_chosen_or_round_every_cell() {
    let mut b = Book::open(budget()).unwrap();
    let was = b.save().unwrap();
    lines(&mut b, "F2:H4", Borders::Outside);
    let of = |b: &Book| ["F2", "G2", "H2", "F3", "G3", "H3", "F4", "G4", "H4"].map(|at| edges(b, at)).join(" ");
    assert_eq!(of(&b), "l-t- --t- -rt- l--- ---- -r-- l--b ---b -r-b");
    // over a save too, and a line more leaves those there are
    let mut b = Book::open(b.save().unwrap()).unwrap();
    assert_eq!(of(&b), "l-t- --t- -rt- l--- ---- -r-- l--b ---b -r-b");
    lines(&mut b, "F2:H2", Borders::Bottom);
    assert_eq!(of(&b), "l-tb --tb -rtb l--- ---- -r-- l--b ---b -r-b");
    lines(&mut b, "F2:H4", Borders::All);
    assert!(of(&b).split(' ').all(|e| e == "lrtb"));
    let c = lines(&mut b, "F2:H4", Borders::Thick);
    assert!(c.styles.iter().any(|m| m.look.edges[0] == Some(Some(Line::Medium)) && m.look.edges[1] == Some(Some(Line::Thin))));
    has(&b.save().unwrap(), STYLES, &[r#"<border><left style="medium"><color indexed="64"/></left><right style="thin"><color indexed="64"/></right><top style="medium"><color indexed="64"/></top><bottom style="thin"><color indexed="64"/></bottom>"#]);
    lines(&mut b, "F2:H4", Borders::None);
    assert!(of(&b).split(' ').all(|e| e == "----"));
    // what is in the cells stays
    assert_eq!(value(&b, 0, "B4"), value(&Book::open(was).unwrap(), 0, "B4"));
}

#[test]
fn an_edge_two_cells_have_is_one() {
    let mut b = Book::open(budget()).unwrap();
    lines(&mut b, "F2:H4", Borders::All);
    let c = lines(&mut b, "G3", Borders::None);
    assert_eq!(c.cells.len(), 5);
    assert_eq!(["G3", "F3", "H3", "G2", "G4"].map(|at| edges(&b, at)).join(" "), "---- l-tb -rtb lrt- lr-b");
    b.undo();
    assert_eq!(["G3", "F3", "H3", "G2", "G4"].map(|at| edges(&b, at)).join(" "), "lrtb lrtb lrtb lrtb lrtb");
    // where there is none, taking them off changes nothing, at the ends of the sheet neither
    b.undo();
    assert!(!b.unsaved() && lines(&mut b, "A1:XFD1", Borders::None).cells.is_empty() && lines(&mut b, "XFD1048576", Borders::None).cells.is_empty() && !b.unsaved());
    lines(&mut b, "XFD1048576", Borders::All);
    assert_eq!(edges(&Book::open(b.save().unwrap()).unwrap(), "XFD1048576"), "lrtb");
}

#[test]
fn lines_there_are_keep_their_kind_their_colour_and_what_else_they_say() {
    let styles = format!(r#"<styleSheet {MAIN}><fonts count="1"><font><sz val="10"/></font></fonts><fills count="1"><fill/></fills><borders count="1"><border diagonalUp="1"><left/><right style="double"><color rgb="FF00FF00"/></right><top/><bottom/><diagonal style="thin"/></border></borders><cellXfs count="1"><xf fontId="0" borderId="0"/></cellXfs><dxfs count="1"><dxf><border><left style="thin"/></border></dxf></dxfs></styleSheet>"#);
    let mut b = Book::open(book(&[("S", r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData>"#)], &[(STYLES, &styles)], "")).unwrap();
    assert_eq!(edges(&b, "A1"), "-r--");
    lines(&mut b, "A1", Borders::Top);
    let new = b.save().unwrap();
    has(&new, STYLES, &[r#"<borders count="2">"#, r#"<border diagonalUp="1"><left/><right style="double"><color rgb="FF00FF00"/></right><top style="thin"><color indexed="64"/></top><bottom/><diagonal style="thin"/></border></borders>"#, r#"borderId="1""#, r#"applyBorder="1""#]);
}

#[test]
fn a_file_without_these_lists_gets_them_in_their_places() {
    for (styles, order) in [
        (format!(r#"<styleSheet {MAIN}><cellXfs><xf/></cellXfs></styleSheet>"#), ["<fonts", "<fills", "<borders", "<cellXfs"]),
        (format!(r#"<styleSheet {MAIN}><fonts/><borders/><cellStyleXfs><xf/></cellStyleXfs><cellXfs><xf/></cellXfs></styleSheet>"#), ["<fonts", "<fills", "<borders", "<cellStyleXfs"]),
    ] {
        let mut b = Book::open(book(&[("S", r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData>"#)], &[(STYLES, &styles)], "")).unwrap();
        b.dress(0, Area::read("A1").unwrap(), Look { ground: Some(Some([1, 2, 3])), size: Some(40), ..Look::default() }, None, Some(Borders::All), NOW).unwrap();
        let new = b.save().unwrap();
        let xml = file(&new, STYLES);
        let at = order.map(|o| xml.find(o).unwrap_or_else(|| panic!("{o} in {xml}")));
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{xml}");
        // the first of each is what a plain cell has, and stays plain
        assert!(xml.contains(r#"<fonts count="2">"#) && xml.contains(r#"<fills count="3">"#) && xml.contains(r#"<borders count="2">"#) && xml.contains(r#"fontId="1""#) && xml.contains(r#"fillId="2""#), "{xml}");
    }
}

#[test]
fn letters_of_another_size_make_their_row_as_high_as_they_need() {
    let sheet = r#"<sheetData><row r="1" ht="15.75"><c r="A1"><v>1</v></c></row><row r="2" ht="40" customHeight="1"><c r="A2"><v>2</v></c></row><row r="3" ht="15.75"><c r="A3"><f>A1*2</f><v>2</v></c></row></sheetData>"#;
    let mut b = Book::open(book(&[("S", sheet)], &[], "")).unwrap();
    let c = size(&mut b, "A1:A2", 20.0).unwrap();
    assert!(c.file.is_some() && c.unsaved && c.at == Some((0, 0, 0)));
    let new = b.save().unwrap();
    // a height a person gave stays, and so does that of the row beside
    has(&new, SHEET, &[r#"<row r="1"><c"#, r#"<row r="2" ht="40" customHeight="1">"#, r#"<row r="3" ht="15.75">"#]);
    has(&new, STYLES, &[r#"<sz val="20"/>"#]);
    // the size it has already changes nothing
    assert!(size(&mut b, "A1:A2", 20.0).unwrap().cells.is_empty());
    // typed on, and taken back with its height
    set(&mut b, 0, &[("A1", "5")]).unwrap();
    assert_eq!(value(&b, 0, "A3"), crate::Value::Number(10.0));
    b.undo();
    let c = b.undo();
    assert!(c.file.is_some() && !b.unsaved());
    has(&b.save().unwrap(), SHEET, &[r#"<row r="1" ht="15.75">"#]);
    for bad in [0.0, 0.5, 410.0] {
        assert!(size(&mut b, "A1", bad).is_err() && !b.unsaved());
    }
    let mut b = Book::open(book(&[("S", r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData><sheetProtection sheet="1"/>"#)], &[], "")).unwrap();
    assert!(size(&mut b, "A1", 20.0).unwrap_err().0.contains("protected") && !b.unsaved());
}

#[test]
fn libreoffice_shows_the_lines_and_the_size() {
    let mut b = Book::open(budget()).unwrap();
    lines(&mut b, "A1:B2", Borders::Thick);
    size(&mut b, "A1", 23.0).unwrap();
    let Some(xml) = converted(&b.save().unwrap(), "fods", "fods") else { eprintln!("LibreOffice is not installed: not looked at"); return };
    assert!(xml[0].contains(r#"fo:font-size="23pt""#) && xml[0].contains(r##"fo:border-left="1.76pt solid #000000""##), "{}", xml[0].split("<office:body").next().unwrap());
}
