use crate::package::Package;
use crate::{Book, Changed, Order, Refused, Value};
use std::collections::BTreeMap;
use std::io::Write;

/// A package of these files, packed or as they are
pub(crate) fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let (mut out, mut directory) = (Vec::new(), Vec::new());
    for (i, (name, text)) in files.iter().enumerate() {
        let mut crc = flate2::Crc::new();
        crc.update(text.as_bytes());
        let (how, data) = if i % 2 == 0 {
            let mut to = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
            to.write_all(text.as_bytes()).unwrap();
            (8u16, to.finish().unwrap())
        } else {
            (0, text.as_bytes().to_vec())
        };
        // every other one says its sizes after its bytes, as programs that write in one go do
        let late = i % 2 == 0;
        let sums = [crc.sum(), data.len() as u32, text.len() as u32].map(u32::to_le_bytes).concat();
        let at = out.len() as u32;
        out.extend([b"PK\x03\x04".as_slice(), &20u16.to_le_bytes(), &(if late { 8u16 } else { 0 }).to_le_bytes(), &how.to_le_bytes(), &[0; 4], &if late { vec![0; 12] } else { sums.clone() }, &(name.len() as u16).to_le_bytes(), &[0; 2], name.as_bytes(), &data].concat());
        if late {
            out.extend([b"PK\x07\x08".as_slice(), &sums].concat());
        }
        directory.extend([b"PK\x01\x02".as_slice(), &20u16.to_le_bytes(), &20u16.to_le_bytes(), &(if late { 8u16 } else { 0 }).to_le_bytes(), &how.to_le_bytes(), &[0; 4], &sums, &(name.len() as u16).to_le_bytes(), &[0; 12], &at.to_le_bytes(), name.as_bytes()].concat());
    }
    let (n, at, long) = (files.len() as u16, out.len() as u32, directory.len() as u32);
    out.extend(directory);
    out.extend([b"PK\x05\x06\0\0\0\0".as_slice(), &n.to_le_bytes(), &n.to_le_bytes(), &long.to_le_bytes(), &at.to_le_bytes(), &[0, 0]].concat());
    out
}

const MAIN: &str = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

/// A workbook of these sheets, each its name and what stands in <worksheet>
pub(crate) fn book(sheets: &[(&str, &str)], more: &[(&str, &str)], names: &str) -> Vec<u8> {
    let of = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let types = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    let (mut list, mut rels, mut parts) = (String::new(), String::new(), String::new());
    for (i, (name, inner)) in sheets.iter().enumerate() {
        let n = i + 1;
        files.insert(format!("xl/worksheets/sheet{n}.xml"), format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<worksheet {MAIN}>{inner}</worksheet>"));
        list += &format!(r#"<sheet name="{name}" sheetId="{n}" r:id="rId{n}"/>"#);
        rels += &format!(r#"<Relationship Id="rId{n}" Type="{of}/worksheet" Target="worksheets/sheet{n}.xml"/>"#);
        parts += &format!(r#"<Override PartName="/xl/worksheets/sheet{n}.xml" ContentType="{types}.worksheet+xml"/>"#);
    }
    rels += &format!(r#"<Relationship Id="s" Type="{of}/styles" Target="styles.xml"/><Relationship Id="t" Type="{of}/sharedStrings" Target="sharedStrings.xml"/><Relationship Id="c" Type="{of}/calcChain" Target="calcChain.xml"/>"#);
    parts += &format!(r#"<Override PartName="/xl/styles.xml" ContentType="{types}.styles+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="{types}.sharedStrings+xml"/><Override PartName="/xl/calcChain.xml" ContentType="{types}.calcChain+xml"/>"#);
    files.insert("[Content_Types].xml".into(), format!(r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{types}.sheet.main+xml"/>{parts}</Types>"#));
    files.insert("_rels/.rels".into(), format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{of}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#));
    files.insert("xl/_rels/workbook.xml.rels".into(), format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#));
    files.insert("xl/workbook.xml".into(), format!("<workbook {MAIN}><sheets>{list}</sheets>{names}</workbook>"));
    files.insert("xl/styles.xml".into(), format!(r##"<styleSheet {MAIN}><numFmts count="1"><numFmt numFmtId="164" formatCode="d mmm yyyy"/></numFmts><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="5"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="9" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/><xf numFmtId="164" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"><alignment horizontal="center"/></xf><xf numFmtId="49" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"><protection locked="0"/></xf></cellXfs></styleSheet>"##));
    files.insert("xl/sharedStrings.xml".into(), format!(r#"<sst {MAIN} count="2" uniqueCount="2"><si><t>Rent</t></si><si><r><t xml:space="preserve">Food </t></r><r><t>&amp; drink</t></r></si></sst>"#));
    files.insert("xl/calcChain.xml".into(), format!(r#"<calcChain {MAIN}><c r="B4" i="1"/></calcChain>"#));
    for (n, t) in more {
        files.insert((*n).into(), (*t).into());
    }
    let mut all: Vec<(&str, &str)> = files.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    all.sort_by_key(|(n, _)| (*n != "[Content_Types].xml", *n != "_rels/.rels"));
    zip(&all)
}

pub(crate) const BUDGET: &str = r#"<dimension ref="A1:C5"/><sheetViews><sheetView workbookViewId="0"/></sheetViews><cols><col min="1" max="1" width="20" customWidth="1"/></cols><sheetData><row r="1" spans="1:3" ht="30" customHeight="1"><c r="A1" t="s"><v>0</v></c><c r="B1"><v>1200</v></c><c r="C1" s="1"><v>0.6</v></c></row><row r="2"><c r="A2" t="s"><v>1</v></c><c r="B2"><v>800</v></c><c r="C2" s="1"><f>B2/B$4</f><v>0.4</v></c></row><row r="4"><c r="B4"><f>SUM(B1:B3)</f><v>2000</v></c><c r="C4" s="2"><v>46380</v></c></row><row r="5"/></sheetData><mergeCells count="1"><mergeCell ref="A5:B5"/></mergeCells><pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/>"#;

pub(crate) fn budget() -> Vec<u8> {
    book(&[("Budget", BUDGET), ("Next", r#"<sheetData><row r="1"><c r="A1"><f>Budget!B4*2</f><v>4000</v></c></row></sheetData>"#)], &[], "")
}

pub(crate) fn set(b: &mut Book, sheet: usize, cells: &[(&str, &str)]) -> Result<Changed, Refused> {
    let cells: Vec<_> = cells.iter().map(|(at, s)| { let a = crate::Area::read(at).unwrap(); (a.top, a.left, (*s).to_string()) }).collect();
    b.set(sheet, &cells, Order::Mdy, 2026)
}
pub(crate) fn value(b: &Book, sheet: usize, at: &str) -> Value {
    let a = crate::Area::read(at).unwrap();
    b.value(sheet, a.top, a.left)
}
fn said(b: &Book, at: &str) -> String {
    let a = crate::Area::read(at).unwrap();
    b.said(0, a.top, a.left, Order::Mdy, 2026).text
}
pub(crate) fn number(n: f64) -> Value {
    Value::Number(n)
}
fn text(s: &str) -> Value {
    Value::Text(s.into())
}
fn file(b: &[u8], name: &str) -> String {
    Package::open(b.to_vec()).unwrap().text(name).unwrap()
}
const SHEET: &str = "xl/worksheets/sheet1.xml";

#[test]
fn a_changed_cell_is_all_that_differs() {
    let old = budget();
    let mut b = Book::open(old.clone()).unwrap();
    set(&mut b, 0, &[("C1", "55%")]).unwrap();
    let new = b.save().unwrap();
    assert_eq!(file(&new, SHEET), file(&old, SHEET).replace(r#"<c r="C1" s="1"><v>0.6</v></c>"#, r#"<c r="C1" s="1"><v>0.55</v></c>"#));
    let (was, is) = (Package::open(old).unwrap().packed(), Package::open(new).unwrap().packed());
    assert_eq!(was.keys().collect::<Vec<_>>(), is.keys().collect::<Vec<_>>());
    for (name, bytes) in was {
        assert!(name == SHEET || is[&name] == bytes, "{name} changed");
    }
}

#[test]
fn cells_rows_and_the_ends_of_a_sheet_are_made_where_they_are_missing() {
    let mut b = Book::open(budget()).unwrap();
    set(&mut b, 0, &[("A3", "Books & <pens>"), ("B3", "50"), ("E1", " wide "), ("D5", "x"), ("B9", "TRUE"), ("A1", "")]).unwrap();
    let new = b.save().unwrap();
    let xml = file(&new, SHEET);
    for part in [
        r#"<dimension ref="A1:E9"/>"#,
        // past what the row said it has
        r#"<row r="1" ht="30" customHeight="1"><c r="A1"/><c r="B1">"#,
        r#"<c r="E1" t="inlineStr"><is><t xml:space="preserve"> wide </t></is></c></row>"#,
        r#"</row><row r="3"><c r="A3" t="inlineStr"><is><t xml:space="preserve">Books &amp; &lt;pens&gt;</t></is></c><c r="B3"><v>50</v></c></row><row r="4">"#,
        r#"<row r="5"><c r="D5" t="inlineStr"><is><t xml:space="preserve">x</t></is></c></row><row r="9"><c r="B9" t="b"><v>1</v></c></row></sheetData>"#,
    ] {
        assert!(xml.contains(part), "{part} is not in {xml}");
    }
    let again = Book::open(new).unwrap();
    assert_eq!(value(&again, 0, "A3"), text("Books & <pens>"));
    // an empty sheet, and one whose tags have a name before a colon
    let sheets = [("One", "<sheetData/>")];
    let mut b = Book::open(book(&sheets, &[], "")).unwrap();
    set(&mut b, 0, &[("B2", "7")]).unwrap();
    assert!(file(&b.save().unwrap(), SHEET).contains(r#"<sheetData><row r="2"><c r="B2"><v>7</v></c></row></sheetData>"#));
    let x = r#"<x:worksheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><x:sheetData><x:row><x:c><x:v>1</x:v></x:c><x:c><x:v>2</x:v></x:c></x:row></x:sheetData></x:worksheet>"#;
    let mut b = Book::open(book(&sheets, &[(SHEET, x)], "")).unwrap();
    set(&mut b, 0, &[("A1", ""), ("C1", "hi")]).unwrap();
    assert!(file(&b.save().unwrap(), SHEET).contains(r#"<x:row><x:c r="A1"/><x:c><x:v>2</x:v></x:c><x:c r="C1" t="inlineStr"><x:is><x:t xml:space="preserve">hi</x:t></x:is></x:c></x:row>"#));
}

#[test]
fn a_result_out_of_date_is_never_left_in_the_file() {
    let mut b = Book::open(budget()).unwrap();
    let c = set(&mut b, 0, &[("B1", "1300")]).unwrap();
    // the total, the share of it, and the other sheet's twice of it
    let stale: Vec<_> = c.cells.iter().filter(|c| c.stale).map(|c| (c.sheet, c.row, c.column)).collect();
    assert_eq!((stale, c.stale), (vec![(0, 1, 2), (0, 3, 1), (1, 0, 0)], 3));
    let new = b.save().unwrap();
    assert!(file(&new, SHEET).contains(r#"<c r="B4"><f>SUM(B1:B3)</f></c>"#) && file(&new, SHEET).contains(r#"<c r="C2" s="1"><f>B2/B$4</f></c>"#));
    assert!(file(&new, "xl/workbook.xml").contains(r#"</sheets><calcPr fullCalcOnLoad="1"/></workbook>"#));
    // Excel's list of them still holds: no formula is gone
    assert!(file(&new, "xl/calcChain.xml").contains("B4"));
    // taken back, the results are what they were
    let back = b.undo();
    assert_eq!((back.stale, back.unsaved, value(&b, 0, "B4")), (0, false, number(2000.0)));
    assert_eq!(file(&b.save().unwrap(), SHEET), file(&budget(), SHEET));
}

#[test]
fn a_formula_typed_over_leaves_excels_list_of_them() {
    let mut b = Book::open(budget()).unwrap();
    set(&mut b, 0, &[("B4", "2100")]).unwrap();
    let new = b.save().unwrap();
    let p = Package::open(new.clone()).unwrap();
    assert!(!p.has("xl/calcChain.xml") && !file(&new, "[Content_Types].xml").contains("calcChain") && !file(&new, "xl/_rels/workbook.xml.rels").contains("calcChain"));
    assert!(file(&new, SHEET).contains(r#"<c r="B4"><v>2100</v></c>"#));
}

#[test]
fn a_formula_many_cells_share_outlives_its_first_cell() {
    let sheet = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1"><f t="shared" ref="B1:B3" si="0">A1*$A$1+SUM(A:A)</f><v>7</v></c></row><row r="2"><c r="A2"><v>2</v></c><c r="B2"><f t="shared" si="0"/><v>8</v></c></row><row r="3"><c r="A3"><v>3</v></c><c r="B3"><f t="shared" si="0"/><v>9</v></c></row></sheetData>"#;
    let mut b = Book::open(book(&[("S", sheet)], &[], "")).unwrap();
    assert_eq!(b.formula(0, 2, 1).unwrap(), "A3*$A$1+SUM(A:A)");
    set(&mut b, 0, &[("B1", "none")]).unwrap();
    let xml = file(&b.save().unwrap(), SHEET);
    assert!(xml.contains(r#"<c r="B2"><f>A2*$A$1+SUM(A:A)</f><v>8</v></c>"#) && xml.contains(r#"<c r="B3"><f>A3*$A$1+SUM(A:A)</f><v>9</v></c>"#), "{xml}");
}

#[test]
fn what_is_typed_is_what_excel_makes_of_it() {
    let mut b = Book::open(budget()).unwrap();
    // typed, the value, and the format a plain cell gets
    let day = 46380.0;
    for (s, v, format) in [
        ("12", number(12.0), None), ("-1,234.5", number(-1234.5), Some(4)), ("1,234", number(1234.0), Some(3)), ("12,34", text("12,34"), None),
        (".5", number(0.5), None), ("1e3", number(1000.0), Some(11)), ("12.3%", number(0.123), Some(10)), ("(5)", number(-5.0), None), ("$1,200", number(1200.0), Some(6)),
        ("true", Value::Bool(true), None), ("#N/A", Value::Error("#N/A".into()), None), ("'007", text("007"), None), ("007", number(7.0), None),
        ("12/24/2026", number(day), Some(14)), ("2026-12-24", number(day), Some(14)), ("24 Dec 2026", number(day), Some(14)), ("Dec 24", number(day), Some(14)), ("12/24", number(day), Some(14)),
        ("2/30/2026", text("2/30/2026"), None), ("2/29/1900", number(60.0), Some(14)), ("1/1/1900", number(1.0), Some(14)), ("18:30", number(18.5 / 24.0), Some(20)), ("6:30 pm", number(18.5 / 24.0), Some(18)), ("25:00", text("25:00"), None),
        ("2026-12-24 18:30", number(day + 18.5 / 24.0), Some(22)), ("1.5.", text("1.5."), None), ("inf", text("inf"), None), ("nan", text("nan"), None), ("1-2-3-4", text("1-2-3-4"), None), ("may", text("may"), None),
    ] {
        let c = set(&mut b, 0, &[("G7", s)]).unwrap();
        assert_eq!((value(&b, 0, "G7"), c.styles.first().map(|s| s.2)), (v, format), "{s}");
        b.undo();
    }
    // a cell of shares, of days, of words
    set(&mut b, 0, &[("C1", "12"), ("C4", "1/2/2027")]).unwrap();
    assert_eq!((value(&b, 0, "C1"), value(&b, 0, "C4")), (number(0.12), number(46389.0)));
    assert_eq!((said(&b, "C1"), said(&b, "C4"), said(&b, "C2"), said(&b, "A2")), ("12%".into(), "1/2/2027".into(), "=B2/B$4".into(), "Food & drink".into()));
    // typed again as it is said, nothing changes
    for (s, v) in [("'5", "'5"), ("'=1", "'=1"), ("'TRUE", "'TRUE"), ("''", "''"), ("0.1", "0.1"), ("1e-20", "1E-20"), ("1234567.891", "1234567.891"), ("18:30:05", "18:30:05")] {
        set(&mut b, 0, &[("G7", s)]).unwrap();
        assert_eq!(said(&b, "G7"), v);
        assert!(set(&mut b, 0, &[("G7", v)]).unwrap().cells.is_empty(), "{s}");
        b.undo();
    }
}

#[test]
fn a_day_in_a_plain_cell_gets_the_look_of_one() {
    let mut b = Book::open(budget()).unwrap();
    let c = set(&mut b, 0, &[("A3", "12/24/2026"), ("D1", "12/25/2026"), ("D2", "3%")]).unwrap();
    assert_eq!(c.styles, [(5, 0, 14), (6, 0, 9)]);
    let new = b.save().unwrap();
    let styles = file(&new, "xl/styles.xml");
    assert!(styles.contains(r#"<cellXfs count="7">"#) && styles.contains(r#"<xf numFmtId="14" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/><xf numFmtId="9" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/></cellXfs>"#), "{styles}");
    assert!(file(&new, SHEET).contains(r#"<c r="A3" s="5"><v>46380</v></c>"#));
}

#[test]
fn a_new_cell_looks_like_its_row_or_its_column() {
    let sheet = r#"<cols><col min="2" max="3" width="9" style="1"/></cols><sheetData><row r="2" s="3" customFormat="1"/></sheetData>"#;
    let mut b = Book::open(book(&[("S", sheet)], &[], "")).unwrap();
    set(&mut b, 0, &[("B1", "12"), ("B2", "12"), ("D1", "12")]).unwrap();
    assert_eq!((value(&b, 0, "B1"), value(&b, 0, "B2"), value(&b, 0, "D1")), (number(0.12), text("12"), number(12.0)));
    assert!(file(&b.save().unwrap(), SHEET).contains(r#"<c r="B1" s="1"><v>0.12</v></c>"#));
    // emptied before it was ever there, nothing is made
    assert!(set(&mut b, 0, &[("C9", "")]).unwrap().cells.is_empty());
}

#[test]
fn undo_goes_back_step_by_step_and_a_save_is_remembered() {
    let mut b = Book::open(budget()).unwrap();
    set(&mut b, 0, &[("B1", "1")]).unwrap();
    set(&mut b, 0, &[("B1", "2"), ("B2", "3")]).unwrap();
    let mark = b.mark();
    // typed while it is written
    set(&mut b, 0, &[("B1", "4")]).unwrap();
    b.kept(mark);
    assert!(b.unsaved() && !b.undo().unsaved && b.undo().unsaved);
    assert_eq!((value(&b, 0, "B1"), value(&b, 0, "B2")), (number(1.0), number(800.0)));
    let c = b.redo();
    assert!(c.undo && c.redo && !c.unsaved && value(&b, 0, "B2") == number(3.0));
    // another change: what was taken back is gone, the saved one with it
    b.undo();
    let c = set(&mut b, 0, &[("B1", "9")]).unwrap();
    assert!(!c.redo && c.unsaved && b.undo().unsaved);
    assert!(!b.undo().undo && b.undo().cells.is_empty());
}

#[test]
fn a_cell_that_can_t_be_changed_says_why_and_nothing_else_is() {
    let table = r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="T" displayName="T" ref="D1:E3"><tableColumns count="2"><tableColumn id="1" name="a"/><tableColumn id="2" name="b"/></tableColumns></table>"#;
    let rels = r#"<Relationships xmlns="x"><Relationship Id="rId1" Type="http://x/table" Target="../tables/table1.xml"/></Relationships>"#;
    let one = BUDGET.replace("<f>SUM(B1:B3)</f>", r#"<f t="array" ref="B4:B4">SUM(B1:B3)</f>"#);
    let mut b = Book::open(book(&[("S", &one)], &[("xl/tables/table1.xml", table), ("xl/worksheets/_rels/sheet1.xml.rels", rels)], "")).unwrap();
    for (at, why) in [("B4", "formula over several cells"), ("E1", "headings of a table"), ("B5", "joined")] {
        let no = set(&mut b, 0, &[("A9", "x"), (at, "1")]).unwrap_err();
        assert!(no.0.contains(why), "{at}: {no}");
    }
    assert!(set(&mut b, 0, &[("A9", "=1+1")]).unwrap_err().0.contains("Formulas"));
    assert!(set(&mut b, 0, &[("A9", &"x".repeat(32_768))]).is_err() && set(&mut b, 9, &[("A1", "x")]).is_err() && !b.unsaved());
    assert!(set(&mut b, 0, &[("E2", "x"), ("A5", "y")]).is_ok());
    // a protected sheet: only what Excel lets one change
    let locked = BUDGET.replace("<mergeCells", r#"<sheetProtection sheet="1"/><mergeCells"#).replace(r#"<c r="B1">"#, r#"<c r="B1" s="4">"#);
    let mut b = Book::open(book(&[("S", &locked)], &[], "")).unwrap();
    assert!(set(&mut b, 0, &[("B2", "1")]).unwrap_err().0.contains("protected") && set(&mut b, 0, &[("B1", "1")]).is_ok());
}

#[test]
fn what_a_formula_reaches_is_found_in_every_way_it_can_name_a_cell() {
    let cells = |f: &str| format!(r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>{f}</f><v>1</v></c></row></sheetData>"#);
    let names = r#"<definedNames><definedName name="Tax">'My ''own'' sheet'!$A$1</definedName></definedNames>"#;
    for (f, yes) in [
        ("A1", true), ("$A$1+2", true), ("SUM(A:A)", true), ("SUM($1:$1)", true), ("SUM(A1:A9)", true), ("sum(a1)", true), ("Tax*2", true), ("tax*2", true), ("'My ''own'' sheet'!A1", true),
        ("INDIRECT(\"A\"&amp;1)", true), ("[1]Other!A1", true), ("SUM((A2,A1))", true), ("nonsense(", true), ("A2:A3 A1:B2", true), ("Gone!A1", true),
        ("A2", false), ("Unheard", false), ("\"A1\"", false), ("SUM(A2:A9)", false), ("LOG10(5)", false), ("{1,2;3,4}", false), ("#REF!+1", false), ("1.5E+3", false),
    ] {
        let mut b = Book::open(book(&[("My 'own' sheet", &cells(f))], &[], names)).unwrap();
        assert_eq!(set(&mut b, 0, &[("A1", "2")]).unwrap().stale == 1, yes, "{f}");
    }
}

#[test]
fn a_formula_over_several_cells_goes_out_of_date_as_a_whole() {
    let sheet = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1"><f t="array" ref="B1:B3">A1:A3*2</f><v>2</v></c><c r="D1"><f>B3+1</f><v>7</v></c></row><row r="2"><c r="A2"><v>2</v></c><c r="B2"><v>4</v></c></row><row r="3"><c r="A3"><v>3</v></c><c r="B3"><v>6</v></c></row></sheetData>"#;
    let mut b = Book::open(book(&[("S", sheet)], &[], "")).unwrap();
    // one it has nothing to do with
    assert_eq!(set(&mut b, 0, &[("F9", "1")]).unwrap().stale, 0);
    assert_eq!(set(&mut b, 0, &[("A3", "4")]).unwrap().stale, 4);
    let xml = file(&b.save().unwrap(), SHEET);
    assert!(xml.contains(r#"<c r="B1"><f t="array" ref="B1:B3">A1:A3*2</f></c>"#) && xml.contains(r#"<c r="B3"/>"#), "{xml}");
}

#[test]
fn a_long_column_of_running_totals_is_followed_at_once() {
    let n = 50_000;
    let rows: String = (1..=n).map(|r| format!(r#"<row r="{r}"><c r="A{r}"><v>1</v></c><c r="B{r}"><f>SUM($A$1:A{r})</f><v>{r}</v></c><c r="C{r}"><f>IF(ISNUMBER(C{0}),C{0},0)+B{r}</f><v>1</v></c></row>"#, r - 1)).collect();
    let mut b = Book::open(book(&[("S", &format!("<sheetData>{rows}</sheetData>"))], &[], "")).unwrap();
    let t = std::time::Instant::now();
    // C1 names a cell above the first: that is an error, whatever changes
    assert_eq!(set(&mut b, 0, &[("A1", "2")]).unwrap().stale, 2 * n);
    assert_eq!(b.undo().stale, 0);
    assert_eq!(set(&mut b, 0, &[(&format!("A{n}"), "2")]).unwrap().stale, 2);
    assert!(t.elapsed() < std::time::Duration::from_secs(20), "{:?}", t.elapsed());
}

#[test]
fn a_damaged_or_hostile_file_is_refused() {
    let one = |sheet: &str| Book::open(book(&[("S", sheet)], &[], "")).map(drop);
    for bad in [
        r#"<sheetData><row r="2"/><row r="1"/></sheetData>"#,
        r#"<sheetData><row r="1"><c r="B1"/><c r="A1"/></row></sheetData>"#,
        r#"<sheetData><row r="1"><c r="A2"/></row></sheetData>"#,
        r#"<sheetData><row r="1"><c r="A1" t="s"><v>99</v></c></row></sheetData>"#,
        r#"<sheetData><row r="1"><c r="A1"><v>abc</v></c></row></sheetData>"#,
        r#"<sheetData><row r="9999999"><c/></row></sheetData>"#,
        r#"<sheetData><row r="1"><c r="A1"><f t="shared" si="4"/></c></row></sheetData>"#,
        "<sheetData><row r=\"1\"><c r=\"A1\"",
    ] {
        assert!(one(bad).is_err(), "{bad}");
    }
    let own = r#"<!DOCTYPE x [<!ENTITY a "aaaa">]><worksheet><sheetData/></worksheet>"#;
    assert!(Book::open(book(&[("S", "")], &[(SHEET, own)], "")).is_err());
    assert!(Book::open(book(&[("S", "<sheetData/>")], &[("_xmlsignatures/origin.sigs", "x")], "")).err().unwrap().0.contains("signed"));
    assert!(Book::open(b"PK\x05\x06".to_vec()).is_err() && Book::open(Vec::new()).is_err());
    assert!(Book::open([0xd0, 0xcf, 0x11, 0xe0].repeat(200)).err().unwrap().0.contains("password"));
    // cut or changed anywhere, it is refused or read, and never ends the app
    let whole = budget();
    for n in (0..whole.len()).step_by(37) {
        let _ = Book::open(whole[..n].to_vec());
        let mut b = whole.clone();
        b[n] ^= 0x55;
        if let Ok(mut b) = Book::open(b) {
            let _ = set(&mut b, 0, &[("B1", "5")]);
            let _ = b.save();
        }
    }
    // a formula within formulas without end
    assert!(crate::formula::read(&"(".repeat(30_000), 0, 0).is_none() && crate::formula::read(&"-".repeat(30_000), 0, 0).is_none());
}

/// Each sheet as LibreOffice reads it, in lines of cells: the file opened in
/// it, worked out anew and written as text. None where it is not installed
fn libreoffice(file: &[u8], sheets: usize) -> Option<Vec<String>> {
    let program = std::env::var("PATH").ok()?.split(':').map(|d| std::path::Path::new(d).join("soffice")).find(|p| p.exists())?;
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().join("book.xlsx");
    std::fs::write(&at, file).unwrap();
    let out = std::process::Command::new(program)
        .arg(format!("-env:UserInstallation=file://{}/profile", dir.path().display()))
        .args(["--headless", "--convert-to", "csv:Text - txt - csv (StarCalc):124,34,76,1,,0,false,false,false,false,false,-1", "--outdir"])
        .arg(dir.path()).arg(&at).output().unwrap();
    let mut all: Vec<_> = std::fs::read_dir(dir.path()).unwrap().filter_map(|f| f.ok().map(|f| f.path())).filter(|p| p.extension().is_some_and(|e| e == "csv")).collect();
    all.sort();
    assert_eq!(all.len(), sheets, "LibreOffice did not open it: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    Some(all.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect())
}

#[test]
fn libreoffice_reads_what_was_saved() {
    let mut b = Book::open(budget()).unwrap();
    set(&mut b, 0, &[("B1", "1300"), ("A3", "Zoë & <Søn> \"x\""), ("B3", "50"), ("D1", "12/24/2026"), ("E2", "TRUE"), ("F9", "'007"), ("A1", "")]).unwrap();
    let Some(sheets) = libreoffice(&b.save().unwrap(), 2) else { eprintln!("LibreOffice is not installed: not looked at"); return };
    // numbers in quotes, words without: the total of the new numbers, and the other sheet's twice of it
    assert_eq!(sheets[0].lines().map(|l| l.trim_end_matches('|')).collect::<Vec<_>>(), [
        "|\"1300\"|\"60%\"|\"12/24/2026\"", "Food & drink|\"800\"|\"37.2093023255814%\"||\"TRUE\"", "\"Zoë & <Søn> \"\"x\"\"\"|\"50\"", "|\"2150\"|\"12/24/2026\"", "", "", "", "", "|||||007"]);
    assert_eq!(sheets[1].trim(), "\"4300\"");
}
