use crate::shift::Lines;
use crate::tests::{book, budget, number, set, value, BUDGET, NOW};
use crate::{Book, Changed, Refused, Value};

fn lines(b: &mut Book, sheet: usize, what: &str, at: u32, count: u32) -> Result<Changed, Refused> {
    b.lines(Lines { sheet, columns: what.ends_with("columns"), at, count, gone: what.starts_with("no ") }, NOW)
}
pub(crate) fn formula(b: &Book, sheet: usize, at: &str) -> String {
    let a = crate::Area::read(at).unwrap();
    b.formula(sheet, a.top, a.left).unwrap_or_default()
}
pub(crate) fn file(b: &[u8], name: &str) -> String {
    crate::package::Package::open(b.to_vec()).unwrap().text(name).unwrap()
}
pub(crate) const SHEET: &str = "xl/worksheets/sheet1.xml";

pub(crate) const OF: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
/// a sheet with all that says where a cell is
pub(crate) fn full() -> Vec<u8> {
    let sheet = r##"<dimension ref="A1:D10"/><sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" state="frozen"/></sheetView></sheetViews><cols><col min="1" max="2" width="20" customWidth="1"/><col min="4" max="4" width="9"/></cols><sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>Item</t></is></c><c r="B1" t="inlineStr"><is><t>Cost</t></is></c></row>
<row r="2" spans="1:4"><c r="A2" s="1"><v>0.5</v></c><c r="B2"><v>10</v></c><c r="C2"><f t="shared" ref="C2:C4" si="0">B2*2</f><v>20</v></c><c r="D2"><f>SUM(B$2:B2)</f><v>10</v></c></row>
<row r="3"><c r="A3" s="1"><v>0.6</v></c><c r="B3"><v>20</v></c><c r="C3"><f t="shared" si="0"/><v>40</v></c><c r="D3"><f>ROW()</f><v>3</v></c></row>
<row r="4"><c r="B4"><v>30</v></c><c r="C4"><f t="shared" si="0"/><v>60</v></c></row>
<row r="6"><c r="B6"><f>SUM(B2:B4)</f><v>60</v></c><c r="C6"><f>SUM(B:B)-B6</f><v>60</v></c></row>
<row r="8"><c r="A8"><f t="array" ref="A8:A9">B2:B3*2</f><v>20</v></c></row><row r="9"><c r="A9"><v>40</v></c></row></sheetData>
<autoFilter ref="A1:B4"/><mergeCells count="2"><mergeCell ref="A3:A4"/><mergeCell ref="F3:G3"/></mergeCells>
<conditionalFormatting sqref="B2:B4 D2:D4"><cfRule type="expression" priority="1"><formula>B2&gt;$B$6</formula></cfRule></conditionalFormatting>
<dataValidations count="2"><dataValidation type="list" sqref="C3"><formula1>$B$2:$B$4</formula1></dataValidation><dataValidation type="whole" sqref="B4"><formula1>B3</formula1></dataValidation></dataValidations>
<hyperlinks><hyperlink ref="A3" location="Next!A1"/></hyperlinks><rowBreaks count="1" manualBreakCount="1"><brk id="5" max="16383" man="1"/></rowBreaks><drawing r:id="d"/><legacyDrawing r:id="v"/>
<extLst><ext uri="{05C60535-1F16-4fd2-B633-F4F36F0B64E0}"><x14:sparklineGroups xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:sparklineGroup><x14:sparklines><x14:sparkline><xm:f>Plan!B2:B4</xm:f><xm:sqref>E3</xm:sqref></x14:sparkline></x14:sparklines></x14:sparklineGroup></x14:sparklineGroups></ext></extLst>"##;
    let next = r#"<sheetData><row r="1"><c r="A1"><f>Plan!B3+Plan!$B$6</f><v>80</v></c><c r="B1"><f>B3</f><v>0</v></c></row></sheetData>"#;
    let rels = format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="d" Type="{OF}/drawing" Target="../drawings/drawing1.xml"/><Relationship Id="v" Type="{OF}/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/><Relationship Id="c" Type="{OF}/comments" Target="../comments1.xml"/></Relationships>"#);
    let at = |n: &str, r: u32| format!("<xdr:{n}><xdr:col>5</xdr:col><xdr:colOff>7</xdr:colOff><xdr:row>{r}</xdr:row><xdr:rowOff>9</xdr:rowOff></xdr:{n}>");
    let drawing = format!(r#"<xdr:wsDr xmlns:xdr="x" xmlns:a="a"><xdr:twoCellAnchor>{}{}<xdr:sp textlink="Plan!$B$6"/></xdr:twoCellAnchor><xdr:twoCellAnchor editAs="oneCell">{}{}<xdr:pic/></xdr:twoCellAnchor></xdr:wsDr>"#, at("from", 1), at("to", 6), at("from", 1), at("to", 6));
    let note = |r: u32| format!(r#"<v:shape id="n{r}"><x:ClientData ObjectType="Note"><x:Anchor>1, 15, {r}, 2, 3, 15, {}, 16</x:Anchor><x:Row>{r}</x:Row><x:Column>1</x:Column></x:ClientData></v:shape>"#, r + 4);
    book(&[("Plan", sheet), ("Next", next)], &[
        ("xl/worksheets/_rels/sheet1.xml.rels", &rels),
        ("xl/drawings/drawing1.xml", &drawing),
        ("xl/drawings/vmlDrawing1.vml", &format!(r#"<xml xmlns:v="v" xmlns:x="x">{}{}</xml>"#, note(1), note(2))),
        ("xl/comments1.xml", r#"<comments><commentList><comment ref="B2"><text><t>one</t></text></comment><comment ref="B3"><text><t>two</t></text></comment></commentList></comments>"#),
        ("xl/charts/chart1.xml", r#"<c:chartSpace xmlns:c="c"><c:val><c:numRef><c:f>Plan!$B$2:$B$4</c:f><c:numCache><c:pt idx="0"><c:v>10</c:v></c:pt></c:numCache></c:numRef></c:val></c:chartSpace>"#),
    ], r#"<definedNames><definedName name="Costs">Plan!$B$2:$B$4</definedName><definedName name="_xlnm.Print_Titles" localSheetId="0">Plan!$1:$1</definedName><definedName name="beside">Plan!A1</definedName></definedNames>"#)
}
pub(crate) fn has(b: &[u8], name: &str, parts: &[&str]) {
    let xml = file(b, name);
    for p in parts {
        assert!(xml.contains(p), "{p}\nin {name}: {xml}");
    }
}

#[test]
fn everything_moves_along_with_rows_put_in() {
    let mut b = Book::open(full()).unwrap();
    // below the third row: two more, which look like it
    let c = lines(&mut b, 0, "rows", 3, 2).unwrap();
    assert!(c.file.is_some() && c.undo && c.unsaved && c.at == Some((0, 3, 0)));
    assert_eq!((formula(&b, 0, "C2"), formula(&b, 0, "C6"), formula(&b, 0, "B8"), formula(&b, 0, "C8")), ("B2*2".into(), "B6*2".into(), "SUM(B2:B6)".into(), "SUM(B:B)-B8".into()));
    assert_eq!((formula(&b, 1, "A1"), formula(&b, 1, "B1")), ("Plan!B3+Plan!$B$8".into(), "B3".into()));
    assert_eq!((value(&b, 0, "B8"), value(&b, 0, "C8"), value(&b, 0, "D3"), value(&b, 0, "A11")), (number(60.0), number(60.0), number(3.0), number(40.0)));
    let new = b.save().unwrap();
    has(&new, SHEET, &[
        r#"<dimension ref="A1:D12"/>"#, r#"<row r="4"><c r="A4" s="1"/></row><row r="5"><c r="A5" s="1"/></row>"#, r#"<c r="C6"><f>B6*2</f><v>60</v></c>"#, r#"<c r="A10"><f t="array" ref="A10:A11">B2:B3*2</f><v>20</v></c>"#,
        r#"<autoFilter ref="A1:B6"/><mergeCells count="2"><mergeCell ref="A3:A6"/><mergeCell ref="F3:G3"/></mergeCells>"#,
        r#"<conditionalFormatting sqref="B2:B6 D2:D6"><cfRule type="expression" priority="1"><formula>B2&gt;$B$8</formula>"#,
        r#"sqref="C3"><formula1>$B$2:$B$6</formula1>"#, r#"sqref="B6"><formula1>B3</formula1>"#, r#"<hyperlink ref="A3" location="Next!A1"/>"#, r#"<brk id="7""#, "<xm:f>Plan!B2:B6</xm:f><xm:sqref>E3</xm:sqref>", r#"topLeftCell="A2""#,
    ]);
    has(&new, "xl/workbook.xml", &["Plan!$B$2:$B$6<", "Plan!$1:$1<", ">Plan!A1<"]);
    has(&new, "xl/charts/chart1.xml", &["<c:f>Plan!$B$2:$B$6</c:f>"]);
    // one grows with what is under it, the other keeps its size
    has(&new, "xl/drawings/drawing1.xml", &["<xdr:row>1</xdr:row>", "<xdr:row>8</xdr:row>", r#"textlink="Plan!$B$8""#, r#"editAs="oneCell"><xdr:from><xdr:col>5</xdr:col><xdr:colOff>7</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>9</xdr:rowOff></xdr:from><xdr:to><xdr:col>5</xdr:col><xdr:colOff>7</xdr:colOff><xdr:row>6</xdr:row>"#]);
}

#[test]
fn what_meant_rows_taken_out_says_so_and_the_rest_goes_up() {
    let mut b = Book::open(full()).unwrap();
    lines(&mut b, 0, "no rows", 2, 1).unwrap();
    assert_eq!((formula(&b, 0, "C2"), formula(&b, 0, "C3"), formula(&b, 0, "B5"), formula(&b, 1, "A1")), ("B2*2".into(), "B3*2".into(), "SUM(B2:B3)".into(), "Plan!#REF!+Plan!$B$5".into()));
    assert_eq!((value(&b, 0, "B5"), value(&b, 0, "C5"), value(&b, 1, "A1")), (number(40.0), number(40.0), Value::Error("#REF!".into())));
    let new = b.save().unwrap();
    // one cell alone is joined no more; nothing is left of what stood only there
    let xml = file(&new, SHEET);
    assert!(!xml.contains("mergeCells") && !xml.contains("hyperlinks") && !xml.contains("sparkline") && !xml.contains("A3:A4"), "{xml}");
    has(&new, SHEET, &[r#"<dataValidations count="1"><dataValidation type="whole" sqref="B3"><formula1>#REF!</formula1>"#, r#"ref="A7:A8">B2:B2*2<"#]);
    let notes = file(&new, "xl/comments1.xml") + &file(&new, "xl/drawings/vmlDrawing1.vml");
    assert!(notes.contains("one") && !notes.contains("two") && notes.contains("n1") && !notes.contains("n2"), "{notes}");
}

#[test]
fn a_rule_whose_first_cell_goes_is_said_from_the_next() {
    let mut b = Book::open(full()).unwrap();
    lines(&mut b, 0, "no rows", 1, 1).unwrap();
    let new = b.save().unwrap();
    has(&new, SHEET, &[r#"sqref="B2:B3 D2:D3"><cfRule type="expression" priority="1"><formula>B2&gt;$B$5</formula>"#]);
    // of the formula many share the first is gone, the others are whole
    assert_eq!((formula(&b, 0, "C2"), formula(&b, 0, "C3"), value(&b, 0, "C2")), ("B2*2".into(), "B3*2".into(), number(40.0)));
    // the notes and the picture stay with their cells
    has(&new, "xl/drawings/vmlDrawing1.vml", &["<x:Anchor>1, 15, 1, 2, 3, 15, 5, 16</x:Anchor><x:Row>1</x:Row>"]);
    has(&new, "xl/drawings/drawing1.xml", &["<xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>", "<xdr:row>5</xdr:row><xdr:rowOff>9</xdr:rowOff>"]);
}

#[test]
fn a_row_put_in_under_a_rule_for_looks_has_it_too() {
    let sheet = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData><conditionalFormatting sqref="A1:B4 D1"><cfRule type="expression" priority="1"><formula>A1&gt;1</formula></cfRule></conditionalFormatting><dataValidations count="1"><dataValidation type="whole" sqref="A1:A4"><formula1>1</formula1></dataValidation></dataValidations><extLst><ext><x14:conditionalFormattings xmlns:x14="x" xmlns:xm="m"><x14:conditionalFormatting><x14:cfRule type="expression" priority="2" id="{1}"><xm:f>A2&gt;1</xm:f></x14:cfRule><xm:sqref>A2:A4</xm:sqref></x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst>"#;
    let mut b = Book::open(book(&[("S", sheet)], &[], "")).unwrap();
    lines(&mut b, 0, "rows", 4, 2).unwrap();
    // what may be typed is no look, and stays with its cells
    has(&b.save().unwrap(), SHEET, &[r#"sqref="A1:B6 D1"><cfRule type="expression" priority="1"><formula>A1&gt;1<"#, r#"sqref="A1:A4"><formula1>"#, "<xm:sqref>A2:A6</xm:sqref>"]);
    lines(&mut b, 0, "columns", 2, 1).unwrap();
    has(&b.save().unwrap(), SHEET, &[r#"sqref="A1:C6 E1""#, "<xm:sqref>A2:A6</xm:sqref>"]);
}

#[test]
fn whole_columns_and_rows_move_only_on_their_own_sheet() {
    let f = "SUM(C:D)+SUM(S!C:D)+SUM(T!C:D)+SUM( T! $C:$D)+SUM([1]S!C:D)+SUM('T'!3:4)+SUM(S!3:4)+SUM('[a.xlsx]S'!3:4)+T!C5+[1]S!C5+SUM(T!C3:D4)";
    let sheet = format!(r#"<sheetData><row r="1"><c r="A1"><f>{f}</f><v>0</v></c></row></sheetData>"#);
    for (what, now) in [
        ("columns", "SUM(D:E)+SUM(S!D:E)+SUM(T!C:D)+SUM( T! $C:$D)+SUM([1]S!C:D)+SUM('T'!3:4)+SUM(S!3:4)+SUM('[a.xlsx]S'!3:4)+T!C5+[1]S!C5+SUM(T!C3:D4)"),
        ("rows", "SUM(C:D)+SUM(S!C:D)+SUM(T!C:D)+SUM( T! $C:$D)+SUM([1]S!C:D)+SUM('T'!3:4)+SUM(S!4:5)+SUM('[a.xlsx]S'!3:4)+T!C5+[1]S!C5+SUM(T!C3:D4)"),
    ] {
        let mut b = Book::open(book(&[("S", &sheet), ("T", "<sheetData/>")], &[], "")).unwrap();
        lines(&mut b, 0, what, 1, 1).unwrap();
        assert_eq!(formula(&b, 0, "A1"), now);
    }
}

#[test]
fn columns_come_and_go_as_rows_do() {
    let mut b = Book::open(full()).unwrap();
    lines(&mut b, 0, "columns", 1, 1).unwrap();
    assert_eq!((formula(&b, 0, "D3"), formula(&b, 0, "E2"), formula(&b, 0, "D6"), formula(&b, 1, "A1")), ("C3*2".into(), "SUM(C$2:C2)".into(), "SUM(C:C)-C6".into(), "Plan!C3+Plan!$C$6".into()));
    let new = b.save().unwrap();
    // as wide as the one before, and looking like it
    has(&new, SHEET, &[r#"<col min="1" max="3" width="20" customWidth="1"/><col min="5" max="5" width="9"/>"#, r#"<c r="A2" s="1"><v>0.5</v></c><c r="B2" s="1"/><c r="C2">"#, r#"<mergeCell ref="G3:H3"/>"#, r#"<autoFilter ref="A1:C4"/>"#, r#"<brk id="5""#]);
    has(&new, "xl/drawings/drawing1.xml", &["<xdr:col>6</xdr:col>"]);
    has(&new, "xl/drawings/vmlDrawing1.vml", &["<x:Anchor>2, 15, 1, 2, 4, 15, 5, 16</x:Anchor><x:Row>1</x:Row><x:Column>2</x:Column>"]);
    let mut b = Book::open(full()).unwrap();
    lines(&mut b, 0, "no columns", 1, 1).unwrap();
    assert_eq!((formula(&b, 0, "B2"), value(&b, 0, "B2"), formula(&b, 0, "B6")), ("#REF!*2".into(), Value::Error("#REF!".into()), "SUM(#REF!)-#REF!".into()));
    has(&b.save().unwrap(), SHEET, &[r#"<col min="1" max="1" width="20" customWidth="1"/><col min="3" max="3" width="9"/>"#]);
}

#[test]
fn undo_goes_back_over_rows_put_in_and_forward_again() {
    let old = budget();
    let mut b = Book::open(old.clone()).unwrap();
    set(&mut b, 0, &[("B1", "1300")]).unwrap();
    lines(&mut b, 0, "rows", 1, 1).unwrap();
    set(&mut b, 0, &[("B2", "100")]).unwrap();
    assert_eq!((value(&b, 0, "B5"), value(&b, 1, "A1"), formula(&b, 1, "A1")), (number(2200.0), number(4400.0), "Budget!B5*2".into()));
    let mark = b.mark();
    b.kept(mark);
    assert!(!b.undo().file.is_some() && value(&b, 0, "B5") == number(2100.0));
    let c = b.undo();
    // what the page needs: the file as it was, and what was typed since
    assert_eq!((c.file.as_deref(), c.at, value(&b, 0, "B4"), formula(&b, 1, "A1")), (Some(&old[..]), Some((0, 1, 0)), number(2100.0), "Budget!B4*2".into()));
    assert!(c.cells.iter().any(|x| (x.sheet, x.row, x.column) == (0, 0, 1) && x.value == number(1300.0)) && c.unsaved && c.undo && c.redo);
    b.undo();
    assert_eq!((value(&b, 0, "B4"), b.undo().cells.len(), b.unsaved()), (number(2000.0), 0, true));
    b.redo();
    assert!(b.redo().file.is_some() && b.unsaved() && value(&b, 0, "B5") == number(2100.0));
    // done again as far as it was saved
    let c = b.redo();
    assert!(!c.redo && !c.unsaved && value(&b, 0, "B5") == number(2200.0));
    // something else done instead: what was taken back is gone
    b.undo();
    b.undo();
    set(&mut b, 0, &[("A3", "x")]).unwrap();
    let c = b.redo();
    assert!(!c.redo && c.file.is_none() && value(&b, 0, "B4") == number(2100.0));
}

#[test]
fn a_change_that_can_t_be_followed_is_refused_and_changes_nothing() {
    let no = |inner: &str, more: &[(&str, &str)], names: &str, what: &str, at: u32, says: &str| {
        let mut b = Book::open(book(&[("S", inner), ("T", "<sheetData/>")], more, names)).unwrap();
        let why = lines(&mut b, 0, what, at, 1).err().unwrap_or_else(|| panic!("{inner}")).0;
        assert!(why.contains(says) && !b.unsaved() && !b.undo().redo, "{why}");
    };
    let cell = r#"<sheetData><row r="2"><c r="A2"><v>1</v></c></row></sheetData>"#;
    no(&format!(r#"{cell}<sheetProtection sheet="1"/>"#), &[], "", "rows", 0, "protected");
    no(&format!("{cell}<controls><control/></controls>"), &[], "", "rows", 0, "can't move along");
    no(&format!(r#"{cell}<extLst><ext><y:new xmlns:y="y" ref="A1"/></ext></extLst>"#), &[], "", "rows", 0, "can't move along");
    no(r#"<sheetData><row r="2"><c r="A2"><f>SUM(S:T!A1)</f><v>1</v></c></row></sheetData>"#, &[], "", "rows", 0, "several sheets");
    no(r#"<sheetData><row r="2"><c r="A2"><f t="array" ref="A2:A4">B2:B4</f><v>1</v></c></row></sheetData>"#, &[], "", "rows", 2, "over several cells");
    no(r#"<sheetData><row r="1048576"><c r="A1048576"><v>1</v></c></row></sheetData>"#, &[], "", "rows", 0, "end of the sheet");
    no(&format!(r#"{cell}<autoFilter ref="A2:B4"/>"#), &[], "", "no rows", 1, "filter");
    no(cell, &[("xl/macrosheets/sheet1.xml", "<x/>")], "", "rows", 0, "can't move along");
    let rels = format!(r#"<Relationships><Relationship Id="t" Type="{OF}/table" Target="../tables/table1.xml"/><Relationship Id="p" Type="{OF}/pivotTable" Target="../pivotTables/pivotTable1.xml"/></Relationships>"#);
    let more = [("xl/worksheets/_rels/sheet1.xml.rels", &*rels), ("xl/tables/table1.xml", r#"<table name="T1" displayName="T1" ref="A2:B4"><autoFilter ref="A2:B4"/><tableColumns><tableColumn name="a"/><tableColumn name="b"><calculatedColumnFormula>A3*2</calculatedColumnFormula></tableColumn></tableColumns></table>"#), ("xl/pivotTables/pivotTable1.xml", r#"<pivotTableDefinition><location ref="D10:E12"/></pivotTableDefinition>"#)];
    no(cell, &more, "", "columns", 1, "part of a table");
    no(cell, &more, "", "no rows", 1, "headings");
    no(cell, &more, "", "rows", 10, "pivot table");
    // a row in it, and one above both
    let mut b = Book::open(book(&[("S", cell)], &more, "")).unwrap();
    lines(&mut b, 0, "rows", 3, 1).unwrap();
    lines(&mut b, 0, "rows", 0, 1).unwrap();
    let new = b.save().unwrap();
    has(&new, "xl/tables/table1.xml", &[r#"ref="A3:B6"><autoFilter ref="A3:B6"/>"#]);
    has(&new, "xl/pivotTables/pivotTable1.xml", &[r#"ref="D12:E14""#]);
    let mut b = Book::open(budget()).unwrap();
    for (what, at, count) in [("rows", 1_048_576, 1), ("rows", 0, 0), ("rows", 5, u32::MAX), ("rows", 0, 10_001), ("no columns", 16_383, 2)] {
        assert!(lines(&mut b, 0, what, at, count).is_err());
    }
    assert!(lines(&mut b, 7, "rows", 0, 1).is_err() && !b.unsaved());
}

#[test]
fn a_result_not_trusted_stays_so_when_rows_move() {
    // one that does not come to the file's result, and one of a function not known
    let sheet = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>SUM(A1:A3)</f><v>99</v></c><c r="C1"><f>NOTKNOWN(A1:A3)</f><v>7</v></c></row><row r="5"><c r="A5"><f>A1+1</f><v>2</v></c></row></sheetData>"#;
    let mut b = Book::open(book(&[("S", sheet)], &[], "")).unwrap();
    let c = lines(&mut b, 0, "rows", 1, 1).unwrap();
    assert_eq!((c.stale, c.kept, value(&b, 0, "C1"), formula(&b, 0, "C1")), (2, 1, number(7.0), "NOTKNOWN(A1:A4)".into()));
    // again: still counted, and in the file only what may be believed
    let c = lines(&mut b, 0, "rows", 0, 1).unwrap();
    assert_eq!((c.stale, c.kept, formula(&b, 0, "B2"), value(&b, 0, "A7")), (2, 1, "SUM(A2:A5)".into(), number(2.0)));
    has(&b.save().unwrap(), SHEET, &["<f>SUM(A2:A5)</f></c>", "<f>NOTKNOWN(A2:A5)</f><v>7</v>"]);
    set(&mut b, 0, &[("A2", "5")]).unwrap();
    assert_eq!((value(&b, 0, "A7"), b.undo().stale), (number(6.0), 2));
}

#[test]
fn libreoffice_reads_a_file_whose_rows_and_columns_moved() {
    let mut b = Book::open(book(&[("Budget", BUDGET), ("Next", r#"<sheetData><row r="1"><c r="A1"><f>Budget!B4*2</f><v>4000</v></c></row></sheetData>"#)], &[], "")).unwrap();
    lines(&mut b, 0, "rows", 1, 2).unwrap();
    lines(&mut b, 0, "columns", 0, 1).unwrap();
    set(&mut b, 0, &[("C2", "50")]).unwrap();
    lines(&mut b, 0, "no rows", 3, 1).unwrap();
    let Some(all) = crate::tests::libreoffice(&b.save().unwrap(), 2) else { eprintln!("LibreOffice is not installed: not looked at"); return };
    assert_eq!(all[0].lines().map(|l| l.trim_end_matches('|')).collect::<Vec<_>>(), ["|Rent|\"1200\"|\"60%\"", "||\"50\"", "", "", "||\"1250\"|\"12/24/2026\""]);
    assert_eq!((all[1].trim(), value(&b, 1, "A1")), ("\"2500\"", number(2500.0)));
}

/// Rows and columns put in real workbooks and taken out again:
/// SHEETS_REAL=<folder> cargo test --release -p commonty-sheets real_ -- --nocapture
#[test]
fn real_workbooks_are_the_same_once_rows_came_and_went() {
    let Ok(dir) = std::env::var("SHEETS_REAL") else { return };
    let (mut done, mut refused, mut slowest) = (0, std::collections::BTreeMap::<&str, usize>::new(), std::time::Duration::ZERO);
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        let name = f.file_name().to_string_lossy().to_string();
        let bytes = std::fs::read(f.path()).unwrap_or_default();
        let Ok(first) = Book::open(bytes.clone()) else { continue };
        for (sheet, what, at) in [(0, "rows", 2), (0, "columns", 1), (1, "rows", 0), (0, "rows", 7)] {
            if first.sheets.get(sheet).is_none_or(|s| s.file.is_none()) {
                continue;
            }
            let mut b = Book::open(bytes.clone()).unwrap();
            let was: Vec<_> = b.formulas_in().map(|(k, x)| (k, b.text_of(x.formula, k.1, k.2))).collect();
            let from = std::time::Instant::now();
            let went = lines(&mut b, sheet, what, at, 3);
            slowest = slowest.max(from.elapsed());
            match went {
                Err(e) => { *refused.entry(e.0).or_default() += 1; println!("  {name} {what}: {}", e.0); continue }
                Ok(c) => assert!(c.file.is_some()),
            }
            if let (Ok(to), true) = (std::env::var("SHEETS_OUT"), at != 7) {
                std::fs::write(std::path::Path::new(&to).join(format!("{name}~{sheet}~{what}~{at}.xlsx")), b.save().unwrap()).unwrap();
            }
            // and taken out of the file as it was, for another program to compare
            let mut out = Book::open(bytes.clone()).unwrap();
            if let (Ok(to), Ok(_)) = (std::env::var("SHEETS_OUT"), lines(&mut out, sheet, &format!("no {what}"), at, 3)) {
                std::fs::write(std::path::Path::new(&to).join(format!("{name}~{sheet}~no {what}~{at}.xlsx")), out.save().unwrap()).unwrap();
            }
            if let Err(e) = lines(&mut b, sheet, &format!("no {what}"), at, 3) {
                println!("  {name} no {what}: {}", e.0);
                continue;
            }
            let is: Vec<_> = b.formulas_in().map(|(k, x)| (k, b.text_of(x.formula, k.1, k.2))).collect();
            let odd: Vec<_> = was.iter().zip(&is).filter(|(a, b)| a != b).take(3).collect();
            assert!(was.len() == is.len() && odd.is_empty(), "{name}: {odd:?}");
            // every number is the one it was
            for (key, x) in first.formulas_in().filter(|(_, x)| x.formula != 0) {
                let now = b.sheets[key.0].get(key.1, key.2).unwrap();
                let same = match (&x.value, &now.value) { (Value::Number(a), Value::Number(b)) => (a - b).abs() <= 1e-9 * a.abs().max(1.0), (a, b) => a == b };
                assert!(same || now.stale || first.formulas[x.formula as usize].again || x.value == Value::Empty, "{name} {key:?}: {:?} {:?}", x.value, now.value);
            }
            assert!(b.save().is_ok(), "{name}");
            done += 1;
        }
    }
    println!("done {done}, the slowest {slowest:?}, refused {refused:?}");
}
