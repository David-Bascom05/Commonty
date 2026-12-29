use crate::package::Package;
use crate::{Book, Changed, Order, Refused, Value};
use std::collections::{BTreeMap, BTreeSet};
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
    b.set(sheet, &cells, Order::Mdy, NOW)
}
pub(crate) fn value(b: &Book, sheet: usize, at: &str) -> Value {
    let a = crate::Area::read(at).unwrap();
    b.value(sheet, a.top, a.left)
}
fn said(b: &Book, at: &str) -> String {
    let a = crate::Area::read(at).unwrap();
    b.said(0, a.top, a.left, Order::Mdy, NOW).text
}
pub(crate) fn number(n: f64) -> Value {
    Value::Number(n)
}
fn text(s: &str) -> Value {
    Value::Text(s.into())
}
/// 26 December 2026, noon
pub(crate) const NOW: f64 = 46_382.5;
pub(crate) fn file(b: &[u8], name: &str) -> String {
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
    // (a function that isn't known here: its result can't be worked out)
    let unknown = |s: &str| s.replace("SUM(B1:B3)", "UNHEARD(B1:B3)");
    let budget = || book(&[("Budget", &unknown(BUDGET)), ("Next", r#"<sheetData><row r="1"><c r="A1"><f>Budget!B4*2</f><v>4000</v></c></row></sheetData>"#)], &[], "");
    let mut b = Book::open(budget()).unwrap();
    let c = set(&mut b, 0, &[("B1", "1300")]).unwrap();
    // the total, which shows what was last saved; the share of it, and the other sheet's twice of it
    let stale: Vec<_> = c.cells.iter().filter(|c| c.stale).map(|c| (c.sheet, c.row, c.column)).collect();
    assert_eq!((stale, c.stale), (vec![(0, 1, 2), (0, 3, 1), (1, 0, 0)], 3));
    let new = b.save().unwrap();
    assert!(file(&new, SHEET).contains(r#"<c r="C2" s="1"><f>B2/B$4</f></c>"#));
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
        assert_eq!((value(&b, 0, "G7"), c.styles.first().and_then(|s| s.look.format)), (v, format), "{s}");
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
    assert_eq!(c.styles.iter().map(|s| (s.style, s.like, s.look.format)).collect::<Vec<_>>(), [(5, 0, Some(14)), (6, 0, Some(9))]);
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
    assert!(set(&mut b, 0, &[("A9", "x"), ("A10", "=1+")]).unwrap_err().0.contains("can't be read"));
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
        // reached: worked out again, or out of date
        let key = (0, 0, 1);
        let around = crate::graph::Around { sheets: &b.sheets, names: &b.names, tables: &b.tables };
        let mut g = crate::graph::Graph::built(1, std::iter::once((key, around.reads(b.formulas[1].tree.as_ref(), key))));
        assert_eq!(g.reached(&[(0, 0, 0)]) == [key], yes, "{f}");
        // and what is not reached stays as it was
        let c = set(&mut b, 0, &[("A1", "2")]).unwrap();
        assert!(yes || c.stale == 0, "{f}");
    }
}

#[test]
fn a_formula_over_several_cells_goes_out_of_date_as_a_whole() {
    let known = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1"><f t="array" ref="B1:B3">A1:A3*2</f><v>2</v></c><c r="D1"><f>B3+1</f><v>7</v></c></row><row r="2"><c r="A2"><v>2</v></c><c r="B2"><v>4</v></c></row><row r="3"><c r="A3"><v>3</v></c><c r="B3"><v>6</v></c></row></sheetData>"#;
    // one that is known is worked out in each of its cells
    let mut b = Book::open(book(&[("S", known)], &[], "")).unwrap();
    assert_eq!(set(&mut b, 0, &[("A3", "4")]).unwrap().stale, 0);
    assert_eq!((value(&b, 0, "B1"), value(&b, 0, "B3"), value(&b, 0, "D1")), (number(2.0), number(8.0), number(9.0)));
    assert!(file(&b.save().unwrap(), SHEET).contains(r#"<c r="B3"><v>8</v></c>"#));
    let sheet = &known.replace("A1:A3*2", "UNHEARD(A1:A3)");
    let mut b = Book::open(book(&[("S", sheet)], &[], "")).unwrap();
    // one it has nothing to do with
    assert_eq!(set(&mut b, 0, &[("F9", "1")]).unwrap().stale, 0);
    assert_eq!(set(&mut b, 0, &[("A3", "4")]).unwrap().stale, 4);
    let xml = file(&b.save().unwrap(), SHEET);
    assert!(xml.contains(r#"<c r="B1"><f t="array" ref="B1:B3">UNHEARD(A1:A3)</f><v>2</v></c>"#) && xml.contains(r#"<c r="B3"><v>6</v></c>"#) && xml.contains(r#"<c r="D1"><f>B3+1</f></c>"#), "{xml}");
}

#[test]
fn a_long_column_of_running_totals_is_followed_at_once() {
    let n = 50_000;
    let rows: String = (1..=n).map(|r| format!(r#"<row r="{r}"><c r="A{r}"><v>1</v></c><c r="B{r}"><f>SUM($A$1:A{r})</f><v>{r}</v></c><c r="C{r}"><f>IF(ISNUMBER(C{0}),C{0},0)+B{r}</f><v>{1}</v></c></row>"#, r - 1, r * (r + 1) / 2)).collect();
    let mut b = Book::open(book(&[("S", &format!("<sheetData>{rows}</sheetData>"))], &[], "")).unwrap();
    let t = std::time::Instant::now();
    // C1 names a cell above the first: that is an error, whatever changes
    let c = set(&mut b, 0, &[("A1", "2")]).unwrap();
    assert_eq!((c.stale, c.cells.len()), (0, 2 * n + 1));
    assert_eq!((value(&b, 0, &format!("B{n}")), value(&b, 0, &format!("C{n}"))), (number(n as f64 + 1.0), number((n * (n + 1) / 2 + n) as f64)));
    assert_eq!(b.undo().stale, 0);
    let c = set(&mut b, 0, &[(&format!("A{n}"), "2")]).unwrap();
    assert_eq!((c.stale, c.cells.len()), (0, 3));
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

use crate::{Across, Area, Look, Numbers};
fn dress(b: &mut Book, at: &str, look: Look, numbers: Option<Numbers>) -> Result<Changed, Refused> {
    b.dress(0, Area::read(at).unwrap(), look, numbers, None, NOW)
}
const STYLES: &str = "xl/styles.xml";

#[test]
fn a_look_changes_only_the_look() {
    let old = budget();
    let mut b = Book::open(old.clone()).unwrap();
    let bold = Look { bold: Some(true), ..Look::default() };
    // words of which some look otherwise, a formula with its result, and a cell that isn't there
    let c = dress(&mut b, "A2:C2", bold, None).unwrap();
    assert_eq!((c.cells.len(), c.stale, c.unsaved), (3, 0, true));
    dress(&mut b, "D9", Look { ground: Some(Some([255, 192, 0])), ..Look::default() }, None).unwrap();
    let new = b.save().unwrap();
    let (was, is) = (file(&old, SHEET), file(&new, SHEET));
    assert_eq!(is, was.replace(r#"<c r="A2" t="s">"#, r#"<c r="A2" t="s" s="5">"#).replace(r#"<c r="B2">"#, r#"<c r="B2" s="5">"#).replace(r#"<c r="C2" s="1">"#, r#"<c r="C2" s="6">"#)
        .replace("</sheetData>", r#"<row r="9"><c r="D9" s="7"/></row></sheetData>"#).replace("A1:C5", "A1:D9"));
    let styles = file(&new, STYLES);
    for part in [
        r#"<fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts>"#,
        r#"<fills count="3">"#, r#"<fill><patternFill patternType="solid"><fgColor rgb="FFFFC000"/><bgColor indexed="64"/></patternFill></fill></fills>"#,
        r#"<cellXfs count="8">"#, r#"<xf numFmtId="9" fontId="1" fillId="0" borderId="0" xfId="0" applyNumberFormat="1" applyFont="1"/>"#, r#"fillId="2""#,
    ] {
        assert!(styles.contains(part), "{part} in {styles}");
    }
    let (was, is) = (Package::open(old.clone()).unwrap().packed(), Package::open(new).unwrap().packed());
    assert!(was.iter().all(|(n, x)| n == SHEET || n == STYLES || is[n] == *x) && was.len() == is.len());
    // taken back, the file is the one it was
    b.undo();
    b.undo();
    assert!(!b.unsaved());
    let back = Package::open(b.save().unwrap()).unwrap().packed();
    assert_eq!(back, was);
}

#[test]
fn a_look_on_a_look_is_one_and_can_be_taken_off() {
    let mut b = Book::open(budget()).unwrap();
    let look = |f: &dyn Fn(&mut Look)| { let mut l = Look::default(); f(&mut l); l };
    dress(&mut b, "C4", look(&|l| l.bold = Some(true)), None).unwrap();
    dress(&mut b, "C4", look(&|l| { l.italic = Some(true); l.under = Some(true); l.colour = Some(Some([192, 0, 0])) }), None).unwrap();
    let c = dress(&mut b, "C4", look(&|l| { l.across = Some(Some(Across::Right)); l.bold = Some(false) }), None).unwrap();
    assert_eq!((c.styles[0].like, c.styles[0].look.italic), (2, Some(true)));
    let new = b.save().unwrap();
    let styles = file(&new, STYLES);
    // its parts in the order Excel wants, and the day it was stays one
    assert!(styles.contains(r#"<font><i/><u/><sz val="11"/><color rgb="FFC00000"/><name val="Calibri"/></font>"#) && styles.contains(r#"<alignment horizontal="right"/></xf></cellXfs>"#), "{styles}");
    // opened again and all taken off: no side, no colour
    let mut b = Book::open(new).unwrap();
    dress(&mut b, "C4", look(&|l| { l.italic = Some(false); l.under = Some(false); l.colour = Some(None); l.across = Some(None) }), None).unwrap();
    let styles = file(&b.save().unwrap(), STYLES);
    assert!(styles.contains(r#"<font><sz val="11"/><name val="Calibri"/></font></fonts>"#) && styles.contains("<alignment/></xf></cellXfs>"), "{styles}");
    // a look it has already changes nothing
    let had = b.unsaved();
    assert!(dress(&mut b, "A1", Look::default(), Some(Numbers::General)).unwrap().cells.is_empty() && b.unsaved() == had);
}

#[test]
fn numbers_are_written_as_picked_and_with_a_digit_more_or_fewer() {
    let mut b = Book::open(budget()).unwrap();
    let mut code = |at: &str, to: Numbers| dress(&mut b, at, Look::default(), Some(to)).unwrap().styles.first().map(|s| (s.look.format, s.code.clone()));
    assert_eq!(code("B1", Numbers::Number), Some((Some(4), None)));
    assert_eq!(code("B1", Numbers::More), Some((Some(165), Some("#,##0.000".into()))));
    assert_eq!(code("B1", Numbers::Fewer), Some((Some(4), None)));
    assert_eq!(code("B1", Numbers::Fewer), Some((Some(165 + 1), Some("#,##0.0".into()))));
    assert_eq!(code("B1", Numbers::Fewer), Some((Some(3), None)));
    assert_eq!(code("B1", Numbers::Fewer), None);
    assert_eq!(code("B1", Numbers::Euros), Some((Some(167), Some(r##""€"#,##0.00"##.into()))));
    assert_eq!(code("C1", Numbers::More), Some((Some(168), Some("0.0%".into()))));
    // a day has no digits after a point
    assert_eq!(code("C4", Numbers::More), None);
    // one that is worked out keeps its result, and a formula reads the same number
    assert_eq!((value(&b, 0, "B1"), value(&b, 0, "B4")), (number(1200.0), number(2000.0)));
    let new = b.save().unwrap();
    let styles = file(&new, STYLES);
    assert!(styles.contains(r#"<numFmts count="5">"#) && styles.contains(r#"formatCode="&quot;€&quot;#,##0.00"/>"#), "{styles}");
    // General goes on from what is seen
    set(&mut b, 0, &[("E1", "3.14159")]).unwrap();
    assert_eq!(dress(&mut b, "E1", Look::default(), Some(Numbers::Fewer)).unwrap().styles[0].code.as_deref(), Some("0.0000"));
    for (from, more, to) in [(r"#,##0_);[Red]\(#,##0\)", true, r"#,##0.0_);[Red]\(#,##0.0\)"), (r#"0.0" a.0";-0.0"#, false, r#"0" a.0";-0"#), ("0.00E+00", true, "0.000E+00"), (r#"_-* #,##0.00\ "x"_-;_-* "-"??\ "x"_-"#, false, r#"_-* #,##0.0\ "x"_-;_-* "-"??\ "x"_-"#)] {
        assert_eq!(crate::styles::decimals(from, more, 0).as_deref(), Some(to));
    }
    for none in ["# ?/?", "@", "h:mm", "0", "\"", "\\", "[", ";;;"] {
        assert_eq!(crate::styles::decimals(none, false, 0), None, "{none}");
    }
}

#[test]
fn a_look_that_can_t_be_given_changes_nothing() {
    let bold = Look { bold: Some(true), ..Look::default() };
    let mut b = Book::open(book(&[("S", r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData><sheetProtection sheet="1"/>"#)], &[], "")).unwrap();
    assert!(dress(&mut b, "A1", bold, None).unwrap_err().0.contains("protected") && !b.unsaved());
    let mut b = Book::open(budget()).unwrap();
    assert!(dress(&mut b, "A1:XFD1048576", bold, None).is_err() && b.dress(9, Area::read("A1").unwrap(), bold, None, None, NOW).is_err() && !b.unsaved());
    // styles that miss what they name, are empty, or have a prefix
    let main = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main""#;
    for styles in [
        format!(r#"<styleSheet {main}><fonts/><fills/><cellXfs><xf fontId="77" fillId="x"/></cellXfs></styleSheet>"#),
        format!(r#"<styleSheet {main}><cellXfs><xf/></cellXfs></styleSheet>"#),
        r#"<x:styleSheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><x:numFmts/><x:fonts><x:font/></x:fonts><x:fills/><x:cellXfs><x:xf/></x:cellXfs></x:styleSheet>"#.to_string(),
        "<styleSheet/>".to_string(),
    ] {
        let mut b = Book::open(book(&[("S", "<sheetData/>")], &[(STYLES, &styles)], "")).unwrap();
        if dress(&mut b, "A1", Look { ground: Some(Some([1, 2, 3])), ..bold }, Some(Numbers::Euros)).is_ok() {
            // saved whole, or not at all
            if let Ok(new) = b.save() {
                assert!(file(&new, STYLES).contains("FF010203") && Book::open(new).is_ok());
            }
        }
    }
}

#[test]
fn libreoffice_shows_the_looks_that_were_saved() {
    let mut b = Book::open(budget()).unwrap();
    set(&mut b, 0, &[("E1", "7.5"), ("E2", "8")]).unwrap();
    dress(&mut b, "E1", Look { bold: Some(true), italic: Some(true), under: Some(true), colour: Some(Some([192, 0, 0])), ground: Some(Some([255, 242, 179])), across: Some(Some(Across::Center)), ..Look::default() }, Some(Numbers::Euros)).unwrap();
    dress(&mut b, "E2", Look::default(), Some(Numbers::Percent)).unwrap();
    let Some(html) = converted(&b.save().unwrap(), "html", "html") else { eprintln!("LibreOffice is not installed: not looked at"); return };
    let html = html[0].to_lowercase();
    let cell = html.split("<td").find(|c| c.contains("€7.50")).unwrap_or_else(|| panic!("{html}"));
    for part in ["<b>", "<i>", "<u>", "#c00000", "#fff2b3", "center"] {
        assert!(cell.contains(part), "{part} in {cell}");
    }
    assert!(html.contains("800.00%"), "{html}");
}

/// Each sheet as LibreOffice reads it, in lines of cells: the file opened in
/// it, worked out anew and written as text. None where it is not installed
pub(crate) fn libreoffice(file: &[u8], sheets: usize) -> Option<Vec<String>> {
    let all = converted(file, "csv:Text - txt - csv (StarCalc):124,34,76,1,,0,false,false,false,false,false,-1", "csv")?;
    assert_eq!(all.len(), sheets);
    Some(all)
}
// the file opened in LibreOffice and written as another kind
pub(crate) fn converted(file: &[u8], to: &str, end: &str) -> Option<Vec<String>> {
    let program = std::env::var("PATH").ok()?.split(':').map(|d| std::path::Path::new(d).join("soffice")).find(|p| p.exists())?;
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().join("book.xlsx");
    std::fs::write(&at, file).unwrap();
    let out = std::process::Command::new(program)
        .arg(format!("-env:UserInstallation=file://{}/profile", dir.path().display()))
        .args(["--headless", "--convert-to", to, "--outdir"])
        .arg(dir.path()).arg(&at).output().unwrap();
    let mut all: Vec<_> = std::fs::read_dir(dir.path()).unwrap().filter_map(|f| f.ok().map(|f| f.path())).filter(|p| p.extension().is_some_and(|e| e == end)).collect();
    all.sort();
    assert!(!all.is_empty(), "LibreOffice did not open it: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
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

/// Every formula of real workbooks against the results in them:
/// SHEETS_REAL=<folder> cargo test --release -p commonty-sheets real_ -- --nocapture
#[test]
fn real_workbooks_come_to_their_own_results() {
    let Ok(dir) = std::env::var("SHEETS_REAL") else { return };
    let mut all = (0, 0, 0);
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        let Ok(b) = Book::open(std::fs::read(f.path()).unwrap_or_default()) else { continue };
        let mut told = 0;
        let n = b.try_all(&mut |s| { told += 1; if told <= 4000 || s.starts_with("OTHER") { println!("  {s}") } });
        if n != (0, 0, 0) {
            println!("{}: {n:?}", f.file_name().to_string_lossy());
        }
        all = (all.0 + n.0, all.1 + n.1, all.2 + n.2);
    }
    println!("ALL same, other, not known: {all:?}");
}

/// Cells that the formulas below look at
const GROUND: &str = r#"<sheetData><row r="1"><c r="A1"><v>5</v></c><c r="B1" t="str"><v>pear</v></c><c r="C1"><v>46023</v></c><c r="D1"><v>-1000</v></c><c r="E1"><v>1.005</v></c></row><row r="2"><c r="A2"><v>3</v></c><c r="B2" t="str"><v>apple</v></c><c r="C2"><v>46054.75</v></c><c r="D2"><v>300</v></c><c r="E2"><v>-2.5</v></c></row><row r="3"><c r="A3"><v>8</v></c><c r="B3" t="str"><v>Pear</v></c><c r="C3"><v>46081</v></c><c r="D3"><v>420</v></c><c r="E3" t="b"><v>1</v></c></row><row r="4"><c r="A4"><v>1</v></c><c r="B4" t="str"><v>fig tree</v></c><c r="C4"><v>46203</v></c><c r="D4"><v>680</v></c><c r="E4" t="str"><v>12</v></c></row><row r="5"><c r="A5"><v>3</v></c><c r="C5"><v>46388</v></c><c r="D5"><v>55.5</v></c><c r="E5" t="e"><v>#N/A</v></c></row></sheetData>"#;

/// Every function, worked out by LibreOffice too
const SUMS: &[&str] = &[
    r##"1+2*3^2"##, r##"-2^2"##, r##"2^-1"##, r##"10%"##, r##"5-3-1"##, r##"1=1.0"##, r##""a"="A""##, r##"A1>B1"##, r##"B2<B1"##, r##"A9=0"##, r##"A9="""##, r##"0.1+0.2-0.3"##, r##"1/0"##, r##""3"+4"##, r##""x"+1"##, r##"-A1%"##, r##"2^3^2"##,
    r##"SUM(A1:A5)"##, r##"SUM(A1:E2)"##, r##"SUM(E1:E5)"##, r##"PRODUCT(A1:A5)"##, r##"SUMSQ(A1:A3)"##, r##"AVERAGE(A1:A5)"##, r##"AVERAGEA(E1:E4)"##, r##"COUNTA(A1:E5)"##, r##"COUNTBLANK(A1:B6)"##, r##"MIN(A1:A5)"##, r##"MAX(A1:A5,99)"##, r##"MIN(B1:B2)"##, r##"MEDIAN(A1:A5)"##, r##"MEDIAN(A1:A4)"##, r##"MODE(A1:A5)"##, r##"LARGE(A1:A5,2)"##, r##"SMALL(A1:A5,2)"##, r##"RANK(A2,A1:A5)"##, r##"RANK(A2,A1:A5,1)"##, r##"RANK.EQ(A3,A1:A5)"##, r##"RANK.AVG(A2,A1:A5)"##,
    r##"STDEV(A1:A5)"##, r##"STDEV.S(A1:A5)"##, r##"STDEVP(A1:A5)"##, r##"STDEV.P(A1:A5)"##, r##"VAR(A1:A5)"##, r##"VAR.S(A1:A5)"##, r##"VARP(A1:A5)"##, r##"VAR.P(A1:A5)"##, r##"STDEV(5)"##, r##"PERCENTILE(A1:A5,0.3)"##, r##"PERCENTILE.INC(A1:A5,0.9)"##, r##"QUARTILE(A1:A5,1)"##, r##"QUARTILE.INC(A1:A5,3)"##, r##"GEOMEAN(A1:A5)"##, r##"HARMEAN(A1:A5)"##, r##"AVEDEV(A1:A5)"##, r##"DEVSQ(A1:A5)"##, r##"CORREL(A1:A5,D1:D5)"##, r##"PEARSON(A1:A5,D1:D5)"##, r##"SLOPE(A1:A5,D1:D5)"##, r##"INTERCEPT(A1:A5,D1:D5)"##, r##"RSQ(A1:A5,D1:D5)"##, r##"MODE.SNGL(A1:A5)"##,
    r##"SUMPRODUCT(A1:A4,D1:D4)"##, r##"SUMPRODUCT((A1:A4>2)*D1:D4)"##, r##"SUMPRODUCT(--(B1:B4="pear"),A1:A4)"##, r##"SUMIF(A1:A5,">2")"##, r##"SUMIF(B1:B5,"pear",A1:A5)"##, r##"SUMIF(B1:B5,"*e*",A1:A5)"##, r##"SUMIF(B1:B5,"p?ar",A1:A5)"##, r##"SUMIF(A1:A5,3,D1)"##, r##"SUMIFS(D1:D5,A1:A5,">1",B1:B5,"<>pear")"##, r##"COUNTIF(A1:A5,3)"##, r##"COUNTIF(B1:B9,"")"##, r##"COUNTIF(B1:B9,"<>")"##, r##"COUNTIF(A1:A5,"<>3")"##, r##"COUNTIFS(A1:A5,">=3",D1:D5,"<500")"##, r##"AVERAGEIF(A1:A5,">2",D1:D5)"##, r##"AVERAGEIF(A1:A5,">99")"##, r##"AVERAGEIFS(D1:D5,A1:A5,3)"##, r##"MAXIFS(D1:D5,A1:A5,"<6")"##, r##"MINIFS(D1:D5,A1:A5,"<4")"##, r##"SUBTOTAL(9,A1:A5)"##, r##"SUBTOTAL(1,A1:A5)"##, r##"SUBTOTAL(103,A1:A5)"##, r##"GCD(24,36,60)"##, r##"LCM(4,6,10)"##,
    r##"IF(A1>3,"yes","no")"##, r##"IF(A1>9,1)"##, r##"IF(FALSE,1,)"##, r##"IFS(A1>9,"a",A1>2,"b")"##, r##"IFS(FALSE,1)"##, r##"IFERROR(1/0,"none")"##, r##"IFERROR(A1,0)"##, r##"IFNA(NA(),7)"##, r##"IFNA(1/0,7)"##, r##"SWITCH(A2,1,"one",3,"three","other")"##, r##"SWITCH(A1,1,"one","other")"##, r##"AND(A1>1,A2>1)"##, r##"OR(A1>9,A2>9)"##, r##"XOR(TRUE,TRUE,TRUE)"##, r##"NOT(A1)"##, r##"CHOOSE(2,"a","b")"##, r##"TRUE()"##, r##"FALSE()"##, r##"NA()"##,
    r##"VLOOKUP(8,A1:D5,4,FALSE)"##, r##"VLOOKUP(4,A1:D5,4,FALSE)"##, r##"VLOOKUP("PEAR",B1:D5,2,0)"##, r##"VLOOKUP("fig*",B1:D5,3,0)"##, r##"VLOOKUP(4,{1,"a";3,"b";5,"c"},2)"##, r##"HLOOKUP(-1000,A1:E3,3,FALSE)"##, r##"LOOKUP(4,{1,3,5},{"a","b","c"})"##, r##"LOOKUP(46100,C1:C5)"##, r##"LOOKUP(46100,C1:C5,D1:D5)"##, r##"MATCH(8,A1:A5,0)"##, r##"MATCH(46100,C1:C5)"##, r##"MATCH("apple",B1:B5,0)"##, r##"MATCH(4,{9,5,3},-1)"##, r##"INDEX(A1:D5,3,4)"##, r##"INDEX(A1:A5,4)"##, r##"INDEX(A1:D1,3)"##, r##"SUM(INDEX(A1:D5,0,1))"##, r##"INDEX(A1:A5,9)"##, r##"ROW()"##, r##"ROW(B7)"##, r##"COLUMN(C1)"##, r##"ROWS(A1:B9)"##, r##"COLUMNS(A1:D1)"##, r##"SUM(OFFSET(A1,1,0,3,1))"##, r##"INDIRECT("A"&3)"##, r##"SUM(INDIRECT("A1:A3"))"##, r##"ISREF(A1)"##,
    r##"CONCATENATE("a",1,"b")"##, r##"CONCAT(B1:B3)"##, r##"TEXTJOIN(", ",TRUE,B1:B5)"##, r##"TEXTJOIN("-",FALSE,A1:A3,"z")"##, r##"N(B1)"##, r##"N(TRUE)"##, r##"T(B1)"##, r##"T(A1)"##, r##"LEN("héllo")"##, r##"LEN(A3)"##, r##"LEFT(B2,3)"##, r##"LEFT(B2)"##, r##"RIGHT(B4,4)"##, r##"MID(B4,2,5)"##, r##"MID("abc",9,2)"##, r##"UPPER(B1)"##, r##"LOWER("ABC")"##, r##"PROPER("the fig-tree o'er")"##, r##"TRIM("  a   b ")"##, r##"CLEAN("ab")"##, r##"SUBSTITUTE("a-b-c","-","+")"##, r##"SUBSTITUTE("a-b-c","-","+",2)"##, r##"REPLACE("abcdef",2,3,"X")"##, r##"FIND("e",B2)"##, r##"FIND("E",B2)"##, r##"SEARCH("E",B2)"##, r##"SEARCH("e","eee",2)"##, r##"REPT("ab",3)"##, r##"EXACT("a","A")"##, r##"CHAR(65)"##, r##"CODE("a")"##, r##"UNICHAR(8364)"##, r##"UNICODE("€")"##, r##"VALUE("12.5")"##, 
    r##"TEXT(1234.567,"#,##0.00")"##, r##"TEXT(0.256,"0.0%")"##, r##"TEXT(5,"000")"##, r##"TEXT(46023,"yyyy-mm-dd")"##, r##"TEXT(46023,"d mmmm yyyy")"##, r##"TEXT(46023,"ddd")"##, r##"TEXT(46054.75,"h:mm AM/PM")"##, r##"TEXT(46054.75,"hh:mm:ss")"##, r##"TEXT(-3.5,"0.00")"##, r##"TEXT(2.675,"0.00")"##, r##"TEXT(999.995,"0.00")"##, r##"TEXT(0,"#,##0")"##, r##"TEXT(1234567,"$#,##0")"##, r##"TEXT(12.5,"0.##")"##, r##"TEXT(46023,"mm/dd/yy")"##,
    r##"ABS(-3)"##, r##"SIGN(-2)"##, r##"SQRT(16)"##, r##"EXP(1)"##, r##"LN(10)"##, r##"LOG(8,2)"##, r##"LOG(100)"##, r##"LOG10(1000)"##, r##"POWER(2,10)"##, r##"MOD(-7,3)"##, r##"MOD(7,-3)"##, r##"MOD(5,0)"##, r##"MOD(1.1,0.1)"##, r##"QUOTIENT(-7,2)"##, r##"INT(-2.5)"##, r##"TRUNC(-2.57,1)"##, r##"ROUND(2.5,0)"##, r##"ROUND(-2.5,0)"##, r##"ROUND(E1,2)"##, r##"ROUND(1234.5,-2)"##, r##"ROUNDUP(2.01,1)"##, r##"ROUNDDOWN(-2.99,1)"##, r##"MROUND(10,3)"##, r##"MROUND(7.5,2)"##, r##"CEILING(2.1,0.5)"##, r##"FLOOR(2.9,0.5)"##, r##"CEILING(-2.1,-1)"##, r##"FLOOR(-2.1,-1)"##, r##"EVEN(1.5)"##, r##"ODD(1.5)"##, r##"EVEN(-1)"##, r##"ODD(0)"##, r##"PI()"##, r##"SIN(1)"##, r##"COS(1)"##, r##"TAN(1)"##, r##"ASIN(0.5)"##, r##"ACOS(0.5)"##, r##"ATAN(1)"##, r##"ATAN2(1,2)"##, r##"SINH(1)"##, r##"COSH(1)"##, r##"TANH(1)"##, r##"DEGREES(PI())"##, r##"RADIANS(180)"##, r##"FACT(6)"##, r##"COMBIN(8,2)"##, r##"PERMUT(8,2)"##, r##"ISEVEN(4)"##, r##"ISODD(4)"##,
    r##"DATE(2026,2,30)*1"##, r##"DATE(2026,14,1)*1"##, r##"DATE(2026,1,0)*1"##, r##"YEAR(C1)"##, r##"MONTH(C2)"##, r##"DAY(C3)"##, r##"HOUR(C2)"##, r##"MINUTE(0.77)"##, r##"SECOND(0.7777)"##, r##"TIME(13,30,15)*1"##, r##"WEEKDAY(C1)"##, r##"WEEKDAY(C1,2)"##, r##"WEEKDAY(C1,3)"##, r##"WEEKNUM(C3)"##, r##"WEEKNUM(C3,2)"##, r##"ISOWEEKNUM(C1)"##, r##"ISOWEEKNUM(C5)"##, r##"EDATE(C1,1)"##, r##"EDATE(DATE(2026,1,31),1)"##, r##"EOMONTH(C1,1)"##, r##"DAYS(C5,C1)"##, r##"DAYS360(C1,C4)"##, r##"DATEDIF(C1,C5,"m")"##, r##"DATEDIF(C1,C5,"y")"##, r##"DATEDIF(C1,C5,"d")"##, r##"YEARFRAC(C1,C4)"##, r##"YEARFRAC(C1,C4,3)"##, r##"DATEVALUE("2026-12-24")"##, r##"NETWORKDAYS(C1,C3)"##, r##"NETWORKDAYS(C1,C3,C1)"##, r##"WORKDAY(C1,10)"##, r##"WORKDAY(C1,-3)"##, r##"WEEKDAY(100)"##,
    r##"PMT(0.05/12,360,200000)"##, r##"PMT(0,10,1000)"##, r##"PV(0.05,10,-100)"##, r##"FV(0.05,10,-100,-50,1)"##, r##"NPER(0.01,-100,1000)"##, r##"RATE(48,-200,8000)"##, r##"IPMT(0.1/12,1,36,8000)"##, r##"PPMT(0.1/12,2,36,8000)"##, r##"SLN(30000,7500,10)"##, r##"SYD(30000,7500,10,1)"##, r##"DB(1000000,100000,6,1,7)"##, r##"DB(1000000,100000,6,2,7)"##, r##"DDB(2400,300,10,1,2)"##, r##"DDB(2400,300,10,10)"##, r##"EFFECT(0.0525,4)"##, r##"NOMINAL(0.053543,4)"##, r##"NPV(0.1,D1:D4)"##, r##"IRR(D1:D4)"##, r##"XNPV(0.09,D1:D4,C1:C4)"##, r##"XIRR(D1:D4,C1:C4)"##,
    r##"ISBLANK(A9)"##, r##"ISERROR(E5)"##, r##"ISERR(E5)"##, r##"ISNA(E5)"##, r##"ISNUMBER(A1)"##, r##"ISTEXT(B1)"##, r##"ISNONTEXT(B1)"##, r##"ISLOGICAL(E3)"##, r##"TYPE(B1)"##, r##"ERROR.TYPE(E5)"##, r##"ADDRESS(2,3)"##, r##"ADDRESS(2,3,4)"##, r##"E5+1"##, r##"SUM(D1:D4)/COUNT(D1:D4)"##, r##"SUM(IF(A1>3,A1:A3,D1:D3))"##,
];

// a sheet of these formulas in column H, without results; the newer ones as Excel writes them
fn sheet_of(all: &[&str]) -> Vec<u8> {
    let cells = Book::open(book(&[("S", GROUND)], &[], "")).unwrap();
    let around = crate::graph::Around { sheets: &cells.sheets, names: &cells.names, tables: &cells.tables };
    let rows: String = all.iter().enumerate().map(|(i, f)| {
        let (f, _) = crate::formula::typed(f, i as u32 + 9, 7, &around, 0, &crate::formula::Uses::new()).unwrap_or_else(|e| panic!("{f}: {e}"));
        format!(r#"<row r="{}"><c r="H{}"><f>{}</f></c></row>"#, i + 10, i + 10, crate::xml::escaped(&f))
    }).collect();
    book(&[("S", &GROUND.replace("</sheetData>", &format!("{rows}</sheetData>")))], &[], "")
}

#[test]
fn every_function_comes_to_what_libreoffice_says() {
    let mut b = Book::open(sheet_of(SUMS)).unwrap();
    set(&mut b, 0, &[("Z1", "1")]).unwrap();
    let Some(there) = libreoffice(&sheet_of(SUMS), 1) else { eprintln!("LibreOffice is not installed: not looked at"); return };
    let mut wrong = Vec::new();
    for (i, f) in SUMS.iter().enumerate() {
        let said = there[0].lines().nth(i + 9).unwrap_or_default().rsplit('|').next().unwrap_or_default().trim_matches('"').replace("\"\"", "\"");
        let cell = b.sheets[0].get(i as u32 + 9, 7).unwrap();
        let same = !cell.stale && match &cell.value {
            Value::Number(n) => said.strip_suffix('%').map_or_else(|| said.parse::<f64>(), |p| p.parse().map(|x: f64| x / 100.0)).is_ok_and(|x| (x - n).abs() <= 1e-9 * n.abs().max(1e-3)),
            Value::Text(s) => **s == *said,
            Value::Bool(b) => said == if *b { "TRUE" } else { "FALSE" },
            Value::Error(e) => **e == *said,
            Value::Empty => false,
        };
        if !same {
            wrong.push(format!("{f}: {:?}{}, there {said}", cell.value, if cell.stale { " (not known)" } else { "" }));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn where_libreoffice_does_otherwise_excels_way_is_taken() {
    let error = |s: &str| Value::Error(s.into());
    let all = [
        (r##""a"&1&TRUE"##, text("a1TRUE")),
        (r##"TRUE>99"##, Value::Bool(true)),
        (r##"SUM(A1,3,"4",TRUE)"##, number(13.0)),
        (r##"COUNT(A1:E4)"##, number(14.0)),
        (r##"MODE(1,2)"##, error("#N/A")),
        (r##"SMALL(A1:A5,9)"##, error("#NUM!")),
        (r##"CHOOSE(9,1)"##, error("#VALUE!")),
        (r##"XLOOKUP("fig tree",B1:B5,A1:A5)"##, number(1.0)),
        (r##"XLOOKUP("plum",B1:B5,A1:A5,"none")"##, text("none")),
        (r##"XLOOKUP(4,A1:A5,D1:D5,,1)"##, number(-1000.0)),
        (r##"XLOOKUP(4,A1:A5,D1:D5,,-1)"##, number(300.0)),
        (r##"XLOOKUP(3,A1:A5,D1:D5,,0,-1)"##, number(55.5)),
        (r##"XMATCH(3,A1:A5)"##, number(2.0)),
        (r##"VALUE("abc")"##, error("#VALUE!")),
        (r##"SQRT(-1)"##, error("#NUM!")),
        (r##"DAY(60)"##, number(29.0)),
    ];
    let mut b = Book::open(sheet_of(&all.iter().map(|x| x.0).collect::<Vec<_>>())).unwrap();
    set(&mut b, 0, &[("Z1", "1")]).unwrap();
    for (i, (f, is)) in all.iter().enumerate() {
        assert_eq!(value(&b, 0, &format!("H{}", i + 10)), *is, "{f}");
    }
}

fn area(s: &str) -> crate::Area {
    crate::Area::read(s).unwrap()
}

#[test]
fn a_formula_is_typed_and_goes_on_being_worked_out() {
    let mut b = Book::open(budget()).unwrap();
    let c = set(&mut b, 0, &[("D1", "=sum(b1:b2)*Next!a1"), ("D2", "=xlookup(800, B1:B2 ,A1:A2)"), ("D4", "=c4+1"), ("D5", "=today()"), ("E1", "=c1")]).unwrap();
    assert_eq!((c.stale, value(&b, 0, "D1"), value(&b, 0, "D2"), value(&b, 0, "D5")), (0, number(8_000_000.0), text("Food & drink"), number(46_382.0)));
    assert_eq!((said(&b, "D1"), said(&b, "D2")), ("=SUM(B1:B2)*Next!A1".into(), "=XLOOKUP(800, B1:B2 ,A1:A2)".into()));
    // a day's look, and a percent's, from the cells it is made of
    assert_eq!(c.styles.iter().filter_map(|s| s.look.format).collect::<BTreeSet<_>>(), BTreeSet::from([9, 14, 164]));
    let day = b.sheets[0].style(3, 3);
    assert_eq!(b.styles.get(day).shape, crate::styles::Shape::Date);
    // typed again as it stands: nothing changes
    assert!(set(&mut b, 0, &[("D2", "=XLOOKUP(800, B1:B2 ,A1:A2)")]).unwrap().cells.is_empty());
    set(&mut b, 0, &[("B2", "900")]).unwrap();
    assert_eq!((value(&b, 0, "D1"), value(&b, 0, "D2"), value(&b, 1, "A1")), (number(2100.0 * 4200.0), Value::Error("#N/A".into()), number(4200.0)));
    let new = b.save().unwrap();
    let xml = file(&new, SHEET);
    assert!(xml.contains("<f>SUM(B1:B2)*Next!A1</f><v>8820000</v>") && xml.contains(r#"t="e"><f>_xlfn.XLOOKUP(800, B1:B2 ,A1:A2)</f>"#) && !file(&new, "xl/workbook.xml").contains("fullCalcOnLoad"), "{xml}");
    let Some(there) = libreoffice(&new, 2) else { return };
    assert!(there[0].starts_with("Rent|\"1200\"|\"60%\"|\"8820000\"|\"60%\""), "{}", there[0]);
    for _ in 0..2 {
        b.undo();
    }
    assert_eq!((b.unsaved(), file(&b.save().unwrap(), SHEET)), (false, file(&budget(), SHEET)));
    b.redo();
    b.redo();
    assert_eq!(value(&b, 0, "D1"), number(2100.0 * 4200.0));
}

#[test]
fn a_formula_excel_would_not_take_is_refused_and_changes_nothing() {
    let mut b = Book::open(budget()).unwrap();
    for (f, why) in [
        ("=1+", "can't be read"), ("=(1", "can't be read"), ("=SUM(1", "can't be read"), ("=IF(A1)", "arguments"), ("=PI(1)", "arguments"), ("=ABS()", "arguments"), ("=SUMIFS(A1:A2,B1:B2)", "arguments"),
        ("=COUNTIF({1,2},1)", "only cells"), ("=FILTER(A1:A2,B1:B2)", "function"), ("=WEBSERVICE(\"http://x\")", "function"), ("=nonsense", "name"), ("=Gone!A1", "sheet"), ("=[1]S!A1", "can't be worked out"),
        ("=A1:A3*2", "several cells"), ("=B9", "own result"), ("=SUM(B1:B20)", "own result"), ("=B4*0+C9", "own result"), ("=T[a]", "part of a table"), ("=A1#", "can't be worked out"),
    ] {
        // (B4 adds up B1 to B3, and C9 looks at it)
        let no = set(&mut b, 0, &[("A20", "x"), ("C9", "=B9"), ("B9", f)]).unwrap_err();
        assert!(no.0.contains(why), "{f}: {no}");
        assert_eq!((b.unsaved(), value(&b, 0, "A20"), value(&b, 0, "B4"), b.stale), (false, Value::Empty, number(2000.0), 0), "{f}");
    }
    assert!(set(&mut b, 0, &[("B9", &format!("=LEN(\"{}\")", "x".repeat(256)))]).is_err() && set(&mut b, 0, &[("B9", &format!("={}1", "1+".repeat(4_096)))]).is_err());
    // (a circle through a formula of the file)
    assert_eq!(set(&mut b, 0, &[("B3", "=B4")]).unwrap_err(), crate::work::ROUND);
    assert_eq!(file(&b.save().unwrap(), SHEET), file(&budget(), SHEET));
}

#[test]
fn a_formula_that_does_not_come_to_the_files_own_result_is_never_trusted() {
    // the file says 7 where this says 3: something about it is not known here
    let sheet = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1"><v>2</v></c><c r="C1"><f>A1+B1</f><v>7</v></c><c r="D1"><f>C1*2</f><v>14</v></c><c r="E1"><f>A1*3</f><v>3</v></c></row></sheetData>"#;
    let mut b = Book::open(book(&[("S", sheet)], &[], "")).unwrap();
    assert_eq!(set(&mut b, 0, &[("A1", "5")]).unwrap().stale, 2);
    assert_eq!(value(&b, 0, "E1"), number(15.0));
    // nor where it is copied to
    b.copy(0, area("C1:C1"), false).unwrap();
    assert_eq!(b.paste(0, area("C2:C2"), NOW).unwrap().stale, 3);
    // a file that asks to be worked out on opening, all of it 0: by a program that does no sums
    let bare = sheet.replace("<v>7</v>", "<v>0</v>").replace("<v>14</v>", "<v>0</v>").replace("<f>A1*3</f><v>3</v>", "<f>A1*3</f>");
    let mut b = Book::open(book(&[("S", &bare)], &[], r#"<calcPr calcId="1" fullCalcOnLoad="1"/>"#)).unwrap();
    assert_eq!(set(&mut b, 0, &[("G1", "5")]).unwrap().stale, 0);
    assert_eq!((value(&b, 0, "C1"), value(&b, 0, "D1"), value(&b, 0, "E1")), (number(3.0), number(6.0), number(3.0)));
}

#[test]
fn cells_are_copied_as_they_are_and_their_formulas_go_along() {
    let mut b = Book::open(budget()).unwrap();
    set(&mut b, 0, &[("C1", "=1/3")]).unwrap();
    b.copy(0, area("B1:C2"), false).unwrap();
    // twice down: a third stays a third, and each formula looks as far from itself as before
    let c = b.paste(0, area("E10:F13"), NOW).unwrap();
    assert_eq!((c.cells.len(), c.at), (8, Some((0, 9, 4))));
    assert_eq!((value(&b, 0, "F12"), said(&b, "F13"), b.sheets[0].style(9, 5)), (number(1.0 / 3.0), "=E13/E$4".into(), 1));
    assert_eq!(value(&b, 0, "F13"), Value::Error("#DIV/0!".into()));
    // where it would look at one that looks at it
    set(&mut b, 0, &[("G2", "=F1"), ("E6", "=F7")]).unwrap();
    b.copy(0, area("E6:E6"), false).unwrap();
    assert_eq!(b.paste(0, area("F1:F1"), NOW).unwrap_err(), crate::work::ROUND);
    // cut: they go on meaning the same cells
    b.copy(0, area("B4:B4"), true).unwrap();
    set(&mut b, 0, &[("B4", "")]).unwrap();
    b.paste(1, area("C3:C3"), NOW).unwrap();
    assert_eq!(b.formula(1, 2, 2).unwrap(), "SUM(Budget!B1:B3)");
    // past the first row there is nothing
    b.copy(0, area("C2:C2"), false).unwrap();
    assert!(b.paste(0, area("A1:A1"), NOW).unwrap_err().0.contains("edge"));
    let new = b.save().unwrap();
    assert!(file(&new, SHEET).contains("<f>E13/E$4</f>"));
    // down, and across
    let mut b = Book::open(budget()).unwrap();
    set(&mut b, 0, &[("D1", "=B1*2")]).unwrap();
    b.fill(0, area("D1:D3"), false, NOW).unwrap();
    assert_eq!((said(&b, "D3"), value(&b, 0, "D2")), ("=B3*2".into(), number(1600.0)));
    b.fill(0, area("D2:E2"), true, NOW).unwrap();
    assert_eq!(said(&b, "E2"), "=C2*2");
    assert!(b.copy(9, area("A1:A1"), false).is_err());
    let all = crate::Area { top: 0, left: 0, bottom: u32::MAX, right: u32::MAX };
    b.copy(0, area("A1:A1"), false).unwrap();
    for wrong in [all, crate::Area { top: 5, bottom: 1, ..area("A1:A1") }] {
        assert!(b.copy(0, wrong, false).is_err() && b.paste(0, wrong, NOW).is_err() && b.fill(0, wrong, true, NOW).is_err());
    }
    assert!(b.paste(0, area("A1:XFD1048576"), NOW).is_err());
}

#[test]
fn a_function_not_known_here_keeps_what_was_last_saved() {
    let sheet = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1" s="1"><f>_xlfn.UNHEARD(A1,2)</f><v>0.5</v></c><c r="C1"><f>B1*2</f><v>1</v></c><c r="D1" t="str"><f>_xludf.OTHER(A1)</f><v>as &lt;it&gt; was</v></c></row><row r="5"><c r="H5"><f>_xlfn.WEBSERVICE("x")</f><v>1</v></c></row></sheetData>"#;
    let old = book(&[("S", sheet)], &[], "");
    let mut b = Book::open(old.clone()).unwrap();
    let c = set(&mut b, 0, &[("A1", "5")]).unwrap();
    let kept: Vec<_> = c.cells.iter().filter(|c| c.kept).map(|c| (c.column, c.value.clone(), c.stale)).collect();
    // what is worked out of it is not known, and never left standing
    assert_eq!((kept, c.stale, c.kept), (vec![(1, number(0.5), true), (3, text("as <it> was"), true)], 3, 2));
    let new = b.save().unwrap();
    // its cell stays letter by letter, and Excel is asked to work it out
    assert_eq!(file(&new, SHEET), file(&old, SHEET).replace("<v>1</v></c><c r=\"B1\"", "<v>5</v></c><c r=\"B1\"").replace("<f>B1*2</f><v>1</v>", "<f>B1*2</f>"));
    assert!(file(&new, "xl/workbook.xml").contains("fullCalcOnLoad"));
    // typed as the file has it, but for its cells; there is nothing it last was
    assert!(set(&mut b, 0, &[("B2", "=unheard(A1,3)")]).unwrap().cells.iter().any(|c| c.row == 1 && c.stale && !c.kept));
    assert!(file(&b.save().unwrap(), SHEET).contains(r#"<c r="B2"><f>_xlfn.UNHEARD(A1,3)</f></c>"#));
    for (f, why) in [("=UNHEARD(A1)", "as many arguments"), ("=NEVER(A1)", "function"), ("=WEBSERVICE(\"y\")", "function")] {
        assert!(set(&mut b, 0, &[("B3", f)]).unwrap_err().0.contains(why), "{f}");
    }
    // cut, it goes along with what it last was; its cells too
    b.copy(0, area("A1:B1"), true).unwrap();
    set(&mut b, 0, &[("A1", ""), ("B1", "")]).unwrap();
    b.paste(0, area("F3:F3"), NOW).unwrap();
    assert_eq!((said(&b, "G3"), value(&b, 0, "G3"), said(&b, "C1"), said(&b, "D1")), ("=UNHEARD(F3,2)".into(), number(0.5), "=G3*2".into(), "=_xludf.OTHER(F3)".into()));
    let new = b.save().unwrap();
    assert!(file(&new, SHEET).contains(r#"<c r="G3" s="1"><f>_xlfn.UNHEARD(F3,2)</f><v>0.5</v></c>"#), "{}", file(&new, SHEET));
    while b.undo().undo {}
    assert_eq!((b.kept, b.stale, file(&b.save().unwrap(), SHEET)), (0, 0, file(&old, SHEET)));
    // the 0 of a program that works nothing out is no result
    let bare = sheet.replace("<v>0.5</v>", "<v>0</v>");
    let mut b = Book::open(book(&[("S", &bare)], &[], r#"<calcPr calcId="1" fullCalcOnLoad="1"/>"#)).unwrap();
    let c = set(&mut b, 0, &[("G1", "5")]).unwrap();
    assert_eq!((c.kept, c.cells.iter().find(|c| (c.row, c.column) == (0, 1)).map(|c| (c.stale, c.kept))), (2, Some((true, false))));
}

fn cut_to(b: &mut Book, sheet: usize, from: &str, to: (usize, &str)) -> Result<Changed, Refused> {
    let a = area(from);
    b.copy(sheet, a, true).unwrap();
    let empty: Vec<_> = (a.top..=a.bottom).flat_map(|r| (a.left..=a.right).map(move |c| (r, c, String::new()))).collect();
    b.set(sheet, &empty, Order::Mdy, NOW).unwrap();
    b.paste(to.0, area(to.1), NOW)
}

#[test]
fn formulas_follow_cells_that_were_cut() {
    let old = file(&budget(), SHEET);
    let mut b = Book::open(budget()).unwrap();
    // the total goes: its share, and the other sheet's twice of it, find it; its own cells stay
    let c = cut_to(&mut b, 0, "B4:B4", (0, "E7")).unwrap();
    assert_eq!((said(&b, "E7"), said(&b, "C2"), b.formula(1, 0, 0).unwrap(), c.stale), ("=SUM(B1:B3)".into(), "=B2/E$7".into(), "Budget!E7*2".into(), 0));
    assert_eq!((value(&b, 0, "C2"), value(&b, 1, "A1")), (number(0.4), number(4000.0)));
    // onto another sheet, and what it looks at after it
    cut_to(&mut b, 0, "E7:E7", (1, "C3")).unwrap();
    assert_eq!((b.formula(1, 2, 2).unwrap(), said(&b, "C2"), b.formula(1, 0, 0).unwrap()), ("Budget!B1:B3".replace("Budget", "SUM(Budget") + ")", "=B2/Next!C$3".into(), "Next!C3*2".into()));
    cut_to(&mut b, 0, "B1:B3", (0, "G1")).unwrap();
    assert_eq!((b.formula(1, 2, 2).unwrap(), said(&b, "C2"), value(&b, 0, "C2")), ("SUM(Budget!G1:G3)".into(), "=G2/Next!C$3".into(), number(0.4)));
    let new = b.save().unwrap();
    let again = Book::open(new.clone()).unwrap();
    assert_eq!((again.formula(1, 0, 0).unwrap(), value(&again, 1, "A1")), ("Next!C3*2".into(), number(4000.0)));
    if let Some(there) = libreoffice(&new, 2) {
        assert!(there[1].starts_with("\"4000\""), "{}", there[1]);
    }
    while b.undo().undo {}
    assert_eq!((b.unsaved(), file(&b.save().unwrap(), SHEET)), (false, old));

    // put in again after that was taken back: they follow again. A second time they stay with the first
    let mut b = Book::open(budget()).unwrap();
    cut_to(&mut b, 0, "B1:B1", (0, "B3")).unwrap();
    b.undo();
    b.paste(0, area("E1:E1"), NOW).unwrap();
    assert_eq!(value(&b, 0, "E1"), number(1200.0));
    let was = said(&b, "B4");
    b.paste(0, area("E9:E9"), NOW).unwrap();
    assert_eq!(said(&b, "B4"), was);
    // copied, or cut where it could not be taken out: nothing follows
    let mut b = Book::open(budget()).unwrap();
    for cut in [false, true] {
        b.copy(0, area("B4:B4"), cut).unwrap();
        b.paste(0, area("E7:E7"), NOW).unwrap();
        assert_eq!(said(&b, "C2"), "=B2/B$4");
    }
}

/// Cells that formulas of real files look at, cut and put below all else: every
/// result stays what it was, or is said to be out of date, and the file is saved and read again
/// SHEETS_REAL=<folder> cargo test --release -p commonty-sheets real_ -- --nocapture
#[test]
fn real_workbooks_come_to_the_same_once_cells_were_moved() {
    let Ok(dir) = std::env::var("SHEETS_REAL") else { return };
    let (mut moved, mut dated, mut refused, mut wrong) = (0, 0, BTreeMap::new(), Vec::new());
    for f in std::fs::read_dir(dir).unwrap() {
        let path = f.unwrap().path();
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(first) = Book::open(bytes.clone()) else { continue };
        // what formulas look at, and of that some areas which each of them looks at whole or not at all
        let (mut areas, mut looked) = (BTreeSet::new(), Vec::new());
        for (s, sheet) in first.sheets.iter().enumerate() {
            for (c, column) in sheet.columns.iter().enumerate() {
                for (r, x) in column.rows.iter().zip(&column.cells).filter(|(_, x)| x.formula != 0) {
                    if let Some(t) = &first.formulas[x.formula as usize].tree {
                        t.each(&mut |e| if let crate::formula::Expr::Ref(e) = e {
                            let on = e.sheet.as_ref().map_or(Some(s), |n| first.sheets.iter().position(|s| s.low == **n));
                            areas.extend(on.zip(e.at(*r, c as u32)).map(|(s, a)| (s, a.top, a.left, a.bottom, a.right)));
                        });
                    }
                }
            }
        }
        for (s, t, l, b, r) in &areas {
            let whole = |(s2, t2, l2, b2, r2): &(usize, u32, u32, u32, u32)| s2 != s || t2 > b || b2 < t || l2 > r || r2 < l || (t2 >= t && b2 <= b && l2 >= l && r2 <= r);
            if looked.len() < 6 && (b - t) < 500 && (r - l) < 50 && first.sheets[*s].file.is_some() && areas.iter().all(whole) {
                looked.push((*s, crate::Area { top: *t, left: *l, bottom: *b, right: *r }));
            }
        }
        for (s, from) in looked {
            let mut b = Book::open(bytes.clone()).unwrap();
            // (what the file has may be from another day, or another program's: compared once it was worked out)
            if b.set(s, &[(1_048_000, from.left, "1".into())], Order::Mdy, NOW).is_err() {
                continue;
            }
            b.copy(s, from, true).unwrap();
            let all = |b: &Book| b.sheets.iter().enumerate().flat_map(|(s, x)| x.columns.iter().enumerate().flat_map(move |(c, k)| k.rows.iter().zip(&k.cells).map(move |(r, x)| ((s, *r, c as u32), x.clone())))).collect::<BTreeMap<_, _>>();
            let was = all(&b);
            let to = crate::Area { top: 1_047_100, bottom: 1_047_100 + from.bottom - from.top, ..from };
            let empty: Vec<_> = (from.top..=from.bottom).flat_map(|r| (from.left..=from.right).map(move |c| (r, c, String::new()))).collect();
            let done = b.set(s, &empty, Order::Mdy, NOW).and_then(|_| b.paste(s, to, NOW));
            if let Err(why) = done {
                *refused.entry(why.0).or_insert(0) += 1;
                continue;
            }
            moved += 1;
            for (k, x) in all(&b).iter().filter(|(_, x)| x.formula != 0) {
                let old = &was[&if k.0 == s && to.holds(k.1, k.2) { (s, k.1 - to.top + from.top, k.2) } else { *k }];
                let same = match (&old.value, &x.value) { (Value::Number(a), Value::Number(b)) => (a - b).abs() <= 1e-9 * a.abs().max(1.0), (a, b) => a == b };
                if !old.stale && x.stale {
                    dated += 1;
                }
                if !old.stale && !x.stale && !same && !b.formulas[x.formula as usize].again {
                    wrong.push(format!("{path:?} {k:?} ={}: {:?}, was {:?}, {from:?}", b.text_of(x.formula, k.1, k.2), x.value, old.value));
                }
            }
            if let Err(why) = b.save() {
                wrong.push(format!("{path:?}: {why}"));
            }
        }
    }
    println!("{moved} moved, {dated} results not known here out of date, refused {refused:?}");
    assert!(wrong.is_empty(), "{} otherwise:\n{}", wrong.len(), wrong[..wrong.len().min(20)].join("\n"));
}

#[test]
fn an_area_follows_the_end_that_was_cut_as_in_excel() {
    let f = |cut: &str, to: &str, sum: &str| {
        let sheet = format!(r#"<sheetData><row r="1"><c r="B1"><v>1</v></c><c r="Z1"><f>{sum}</f><v>1</v></c></row></sheetData>"#);
        let mut b = Book::open(book(&[("S", &sheet), ("It's", "<sheetData/>")], &[], "")).unwrap();
        let (on, to) = to.strip_prefix('!').map_or((0, to), |t| (1, t));
        cut_to(&mut b, 0, cut, (on, to)).unwrap();
        said(&b, "Z1")
    };
    for (cut, to, sum, is) in [
        // its last row further down, or up; its first
        ("B5:B5", "B9", "SUM(B2:B5)", "=SUM(B2:B9)"), ("B5:B5", "B3", "SUM(B2:B5)", "=SUM(B2:B4)"), ("A2:C2", "A1", "SUM($B$2:B5)", "=SUM($B$1:B5)"), ("B2:B3", "B3", "SUM(B2:B5)", "=SUM(B3:B5)"),
        // across
        ("D2:D2", "F2", "SUM(B2:D2)", "=SUM(B2:F2)"), ("B1:B3", "A1", "SUM(B2:D2)", "=SUM(A2:D2)"),
        // past the other end, out of line, from the middle, or half of it: as it was
        ("B5:B5", "B1", "SUM(B2:B5)", "=SUM(B2:B5)"), ("B5:B5", "C5", "SUM(B2:B5)", "=SUM(B2:B5)"), ("B3:B3", "B9", "SUM(B2:B5)", "=SUM(B2:B5)"), ("B2:B5", "E2", "SUM(B2:C5)", "=SUM(B2:C5)"), ("B5:B5", "!B5", "SUM(B2:B5)", "=SUM(B2:B5)"),
        // whole, however it is written
        ("B2:C5", "D3", "SUM(C$5:$B2)+B:B+S!B2", "=SUM(E$6:$D3)+B:B+S!D3"), ("B2:B5", "!A1", "SUM( B2 : B5 )", "=SUM( 'It''s'!A1:A4 )"), ("B2:B5", "D2", "SUM('It''s'!B2:B5,B2)&\"B2\"", "=SUM('It''s'!B2:B5,D2)&\"B2\""),
        // in what is not known here too
        ("B2:B2", "D2", "[1]S!B2+(B2,B3)", "=[1]S!B2+(D2,B3)"),
    ] {
        assert_eq!(f(cut, to, sum), is, "{sum}, {cut} to {to}");
    }
    // one formula many share: each follows for itself, and the others stay
    let shared = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1"><f t="shared" ref="B1:B3" si="0">A1*2</f><v>2</v></c></row><row r="2"><c r="A2"><v>2</v></c><c r="B2"><f t="shared" si="0"/><v>4</v></c></row><row r="3"><c r="A3"><v>3</v></c><c r="B3"><f t="shared" si="0"/><v>6</v></c></row></sheetData>"#;
    let mut b = Book::open(book(&[("S", shared)], &[], "")).unwrap();
    cut_to(&mut b, 0, "A1:A1", (0, "D1")).unwrap();
    assert_eq!((said(&b, "B1"), said(&b, "B2"), said(&b, "B3")), ("=D1*2".into(), "=A2*2".into(), "=A3*2".into()));
    let back = Book::open(b.save().unwrap()).unwrap();
    assert_eq!((said(&back, "B1"), said(&back, "B3"), value(&back, 0, "B3")), ("=D1*2".into(), "=A3*2".into(), number(6.0)));
    // what can't follow is said, and nothing is put in
    let names = r#"<definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">S!$A$1:$A$1</definedName><definedName name="Rate">S!$A$2</definedName></definedNames>"#;
    let array = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="A2"><v>2</v></c><c r="B1"><f t="array" ref="B1">SUM(A3:A4*2)</f><v>0</v></c></row></sheetData>"#.replace(r#"<c r="A2"><v>2</v></c>"#, "");
    let mut b = Book::open(book(&[("S", &array)], &[], names)).unwrap();
    assert!(cut_to(&mut b, 0, "A2:A2", (0, "D2")).unwrap_err().0.contains("have a name"));
    assert!(cut_to(&mut b, 0, "A3:A4", (0, "D3")).unwrap_err().0.contains("several cells"));
    cut_to(&mut b, 0, "A1:A1", (0, "D1")).unwrap();
}

#[test]
fn a_hostile_formula_ends_and_takes_no_room() {
    let t = std::time::Instant::now();
    let names = r#"<definedNames><definedName name="Loop">Loop+Loop</definedName><definedName name="One">Two&amp;Two</definedName><definedName name="Two">One&amp;One</definedName></definedNames>"#;
    let long = "B1+".repeat(10_000) + "1";
    let deep = "(".repeat(99) + "1" + &")".repeat(99);
    let ifs = "IF(1,".repeat(90) + "1" + &")".repeat(90);
    let minus = "-".repeat(99) + "1";
    let heavy = "SUMPRODUCT(A1:Z1048576*A1:Z1048576)";
    let many = "SUMPRODUCT(".repeat(40) + "ROW(1:60000)*ROW(1:60000)" + &")".repeat(40);
    let rows: String = ["Loop", "One", &long, &deep, &ifs, &minus, heavy, &many, "REPT(\"x\",1E+300)", "FACT(1E+300)", "INDIRECT(\"C\"&ROW())", "OFFSET(A1,1E+15,-1E+15)", "NETWORKDAYS(1,1E+300)", "COMBIN(1E+14,1E+14)", "DATE(9999,1E+14,1)", "A2:A1048576+1", "POWER(10,308)*10"].iter().enumerate()
        .map(|(i, f)| format!(r#"<row r="{0}"><c r="A{0}"><v>1</v></c><c r="C{0}"><f>{1}</f><v>0</v></c></row>"#, i + 1, crate::xml::escaped(f))).collect();
    let mut b = Book::open(book(&[("S", &format!("<sheetData>{rows}</sheetData>"))], &[], &format!(r#"{names}<calcPr fullCalcOnLoad="1"/>"#))).unwrap();
    set(&mut b, 0, &[("B1", "2")]).unwrap();
    assert_eq!((value(&b, 0, "C4"), value(&b, 0, "C17")), (number(1.0), Value::Error("#NUM!".into())));
    b.save().unwrap();
    assert!(t.elapsed() < std::time::Duration::from_secs(20), "{:?}", t.elapsed());
}

/// Looks given in real workbooks, saved, and opened again:
/// SHEETS_REAL=<folder> cargo test --release -p commonty-sheets real_ -- --nocapture
#[test]
fn real_workbooks_take_looks_and_keep_the_rest() {
    let Ok(dir) = std::env::var("SHEETS_REAL") else { return };
    let (mut done, mut refused, mut odd) = (0, 0, 0);
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        let Ok(mut b) = Book::open(std::fs::read(f.path()).unwrap_or_default()) else { continue };
        // SHEETS_SIZE: with letters of another size too, for which the file is made anew
        let look = Look { bold: Some(true), ground: Some(Some([255, 242, 179])), across: Some(Some(Across::Center)), size: std::env::var("SHEETS_SIZE").ok().map(|_| 36), ..Look::default() };
        match b.dress(0, Area::read("A1:J20").unwrap(), look, Some(Numbers::Euros), Some(crate::Borders::All), NOW) {
            Ok(c) => assert!(look.size.is_some() || (c.stale == 0 && !c.cells.is_empty())),
            Err(e) => { println!("{}: {}", f.file_name().to_string_lossy(), e.0); refused += 1; continue }
        }
        match b.save() {
            Ok(new) => { done += 1; if let Ok(to) = std::env::var("SHEETS_OUT") { std::fs::write(std::path::Path::new(&to).join(format!("{done}.xlsx")), new).unwrap() } }
            Err(e) => { println!("ODD {}: {}", f.file_name().to_string_lossy(), e.0); odd += 1 }
        }
    }
    println!("saved {done}, refused {refused}, not saved {odd}");
    assert_eq!(odd, 0);
}
