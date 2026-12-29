use crate::package::Package;
use crate::shift_tests::{file, full, has, OF, SHEET};
use crate::tests::{book, converted, set, NOW};
use crate::{empty, Area, Book, Changed, Chart, Kind, Place, Refused};

const DRAWING: &str = "xl/drawings/drawing1.xml";
const TYPES: &str = "[Content_Types].xml";
const PLACE: Place = Place { from: (4, 10.0, 1, 0.0), to: (11, 0.0, 16, 5.0) };

fn area(top: u32, left: u32, bottom: u32, right: u32) -> Area {
    Area { top, left, bottom, right }
}
fn add(b: &mut Book, a: Area, kind: Kind) -> Result<(Changed, Option<String>), Refused> {
    b.chart(0, &Chart::Add { area: a, kind, place: PLACE }, NOW)
}
fn typed(cells: &[(&str, &str)]) -> Book {
    let mut b = Book::open(empty().unwrap()).unwrap();
    set(&mut b, 0, cells).unwrap();
    b
}
fn sales() -> Book {
    typed(&[("A1", "Month"), ("B1", "In"), ("C1", "Out & back"), ("A2", "Jan"), ("B2", "10"), ("C2", "4"), ("A3", "Feb"), ("B3", "30"), ("C3", "-6"), ("A4", "Mar"), ("B4", "20")])
}
// what each series draws: its name, what stands along it, its numbers
fn drawn(b: &Book, chart: &str) -> Vec<[String; 3]> {
    let xml = file(&b.save().unwrap(), chart);
    let of = |s: &str, tag: &str| s.split(&format!("<c:{tag}>")).nth(1).and_then(|x| x.split("<c:f>").nth(1)).and_then(|x| x.split("</c:f>").next()).unwrap_or("").to_string();
    xml.split("<c:ser>").skip(1).map(|s| [of(s, "tx"), of(s, "cat") + &of(s, "xVal"), of(s, "val") + &of(s, "yVal")]).collect()
}
fn made(cells: &[(&str, &str)], a: Area, kind: Kind) -> Vec<[String; 3]> {
    let mut b = typed(cells);
    add(&mut b, a, kind).unwrap();
    drawn(&b, "xl/charts/chart1.xml")
}

#[test]
fn a_chart_is_made_of_the_cells_chosen_and_nothing_else_differs() {
    let mut b = sales();
    b.kept(b.mark());
    let before = Package::open(b.save().unwrap()).unwrap().packed();
    // from one cell: all around it
    let (c, id) = add(&mut b, area(2, 1, 2, 1), Kind::Columns).unwrap();
    assert_eq!((c.at, c.file.is_some(), c.undo, c.unsaved, id.as_deref()), (Some((0, 0, 0)), true, true, true, Some("rId1")));
    assert_eq!(drawn(&b, "xl/charts/chart1.xml"), [["'Sheet1'!$B$1", "'Sheet1'!$A$2:$A$4", "'Sheet1'!$B$2:$B$4"], ["'Sheet1'!$C$1", "'Sheet1'!$A$2:$A$4", "'Sheet1'!$C$2:$C$4"]]);
    let bytes = b.save().unwrap();
    has(&bytes, "xl/charts/chart1.xml", &["<c:v>Out &amp; back</c:v>", "<c:pt idx=\"1\"><c:v>-6</c:v></c:pt></c:numCache>", "<c:ptCount val=\"3\"/>", "<c:v>Mar</c:v>", "<c:legend>"]);
    has(&bytes, DRAWING, &["<xdr:from><xdr:col>4</xdr:col><xdr:colOff>95250</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>", "r:id=\"rId1\""]);
    has(&bytes, TYPES, &["/xl/charts/chart1.xml", "/xl/drawings/drawing1.xml"]);
    has(&bytes, SHEET, &["r:id=\"rId1\"/></worksheet>"]);
    let after = Package::open(bytes).unwrap().packed();
    for (name, was) in &before {
        assert_eq!(after[name] == *was, ![SHEET, "[content_types].xml"].contains(&&**name), "{name}");
    }
    // a second one goes into the same drawing, under a name of its own
    let (_, id) = add(&mut b, area(0, 0, 3, 1), Kind::Pie).unwrap();
    assert_eq!(id.as_deref(), Some("rId2"));
    has(&b.save().unwrap(), DRAWING, &["id=\"2\" name=\"Chart 1\"", "id=\"3\" name=\"Chart 2\""]);
    b.undo();
    let c = b.undo();
    assert!(!c.unsaved && c.file.is_some());
    assert_eq!(Package::open(b.save().unwrap()).unwrap().packed(), before);
    assert!(b.redo().unsaved);
}

#[test]
fn what_is_drawn_is_told_from_the_cells_as_excel_does() {
    let s = |a: &str| format!("'Sheet1'!{a}");
    let one = |n: &str, x: &str, y: &str| [if n.is_empty() { String::new() } else { s(n) }, if x.is_empty() { String::new() } else { s(x) }, s(y)];
    // numbers alone: no names, nothing along
    assert_eq!(made(&[("A1", "1"), ("A2", "2"), ("A3", "3")], area(0, 0, 2, 0), Kind::Lines), [one("", "", "$A$1:$A$3")]);
    // more columns than rows: each row is a series
    let across = [("B1", "Q1"), ("C1", "Q2"), ("D1", "Q3"), ("A2", "North"), ("B2", "1"), ("C2", "2"), ("D2", "3"), ("A3", "South"), ("B3", "4"), ("C3", "5"), ("D3", "6")];
    assert_eq!(made(&across, area(0, 0, 2, 3), Kind::Columns), [one("$A$2", "$B$1:$D$1", "$B$2:$D$2"), one("$A$3", "$B$1:$D$1", "$B$3:$D$3")]);
    // days along, and years, which Excel would draw as numbers
    assert_eq!(made(&[("A1", "Day"), ("B1", "Kg"), ("A2", "2026-01-02"), ("B2", "80"), ("A3", "2026-01-09"), ("B3", "79")], area(0, 0, 2, 1), Kind::Lines), [one("$B$1", "$A$2:$A$3", "$B$2:$B$3")]);
    assert_eq!(made(&[("A1", "Year"), ("B1", "Sold"), ("A2", "2024"), ("B2", "8"), ("A3", "2025"), ("B3", "9")], area(0, 0, 2, 1), Kind::Bars), [one("$B$1", "$A$2:$A$3", "$B$2:$B$3")]);
    // words, days beside them, amounts: the days are no amount
    let paid = [("A1", "What"), ("B1", "Day"), ("C1", "Paid"), ("A2", "Rent"), ("B2", "2026-01-02"), ("C2", "80"), ("A3", "Food"), ("B3", "2026-01-09"), ("C3", "79")];
    assert_eq!(made(&paid, area(0, 0, 2, 2), Kind::Lines), [one("$C$1", "$A$2:$A$3", "$C$2:$C$3")]);
    // numbers in the first column are a series, but across for dots
    let two = [("A1", "Long"), ("B1", "Wide"), ("A2", "3"), ("B2", "8"), ("A3", "7"), ("B3", "9")];
    assert_eq!(made(&two, area(0, 0, 2, 1), Kind::Columns), [one("$A$1", "", "$A$2:$A$3"), one("$B$1", "", "$B$2:$B$3")]);
    assert_eq!(made(&two, area(0, 0, 2, 1), Kind::Dots), [one("$B$1", "$A$2:$A$3", "$B$2:$B$3")]);
    // whole columns end where their cells do, a column of notes is none, a pie has one series
    let mut b = sales();
    set(&mut b, 0, &[("D1", "Note"), ("D2", "x")]).unwrap();
    add(&mut b, area(0, 0, 1_048_575, 3), Kind::Areas).unwrap();
    assert_eq!(drawn(&b, "xl/charts/chart1.xml").iter().map(|s| s[2].clone()).collect::<Vec<_>>(), [s("$B$2:$B$4"), s("$C$2:$C$4")]);
    add(&mut b, area(0, 0, 3, 2), Kind::Pie).unwrap();
    assert_eq!(drawn(&b, "xl/charts/chart2.xml").len(), 1);
}

#[test]
fn a_chart_goes_where_it_is_put_and_keeps_all_else() {
    let drawing = |kind: &str, ends: &str| format!(r#"<d:wsDr xmlns:d="x" xmlns:r="r"><d:twoCellAnchor><d:from/><d:to/><d:pic/></d:twoCellAnchor><d:{kind} own="1">{ends}<d:graphicFrame macro=""><c:chart xmlns:c="c" r:id="a"/></d:graphicFrame><d:clientData fLocksWithSheet="0"/></d:{kind}></d:wsDr>"#);
    let with = |d: &str| {
        let rel = |all: &str| format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{all}</Relationships>"#);
        book(&[("One", r#"<sheetData><row r="1"><c r="A1"><v>5</v></c></row></sheetData><drawing r:id="d"/>"#)], &[
            ("xl/worksheets/_rels/sheet1.xml.rels", &rel(&format!(r#"<Relationship Id="d" Type="{OF}/drawing" Target="../drawings/drawing1.xml"/>"#))), (DRAWING, d),
            ("xl/drawings/_rels/drawing1.xml.rels", &rel(&format!(r#"<Relationship Id="a" Type="{OF}/chart" Target="../charts/chart7.xml"/>"#))), ("xl/charts/chart7.xml", "<c:chartSpace xmlns:c=\"c\"/>"),
            ("xl/charts/_rels/chart7.xml.rels", &rel(r#"<Relationship Id="s" Type="x/chartStyle" Target="style7.xml"/>"#)), ("xl/charts/style7.xml", "<s/>"),
        ], "")
    };
    let to = "<d:from><d:col>4</d:col><d:colOff>95250</d:colOff><d:row>1</d:row><d:rowOff>0</d:rowOff></d:from><d:to><d:col>11</d:col><d:colOff>0</d:colOff><d:row>16</d:row><d:rowOff>47625</d:rowOff></d:to>";
    for (kind, ends, now) in [("twoCellAnchor", "<d:from/><d:to/>", ""), ("oneCellAnchor", r#"<d:from/><d:ext cx="1" cy="2"/>"#, r#" editAs="oneCell""#), ("absoluteAnchor", r#"<d:pos x="1" y="2"/><d:ext cx="1" cy="2"/>"#, r#" editAs="absolute""#)] {
        let mut b = Book::open(with(&drawing(kind, ends))).unwrap();
        b.chart(0, &Chart::Put { chart: "a".into(), place: PLACE }, NOW).unwrap();
        has(&b.save().unwrap(), DRAWING, &[&format!(r#"<d:pic/></d:twoCellAnchor><d:twoCellAnchor own="1"{now}>{to}<d:graphicFrame macro=""><c:chart xmlns:c="c" r:id="a"/></d:graphicFrame><d:clientData fLocksWithSheet="0"/></d:twoCellAnchor></d:wsDr>"#)]);
    }
    // taken out, with what only it used
    let first = with(&drawing("twoCellAnchor", "<d:from><d:col>3</d:col><d:row>2</d:row></d:from><d:to/>"));
    let mut b = Book::open(first.clone()).unwrap();
    let (c, _) = b.chart(0, &Chart::Delete { chart: "a".into() }, NOW).unwrap();
    assert_eq!(c.at, Some((0, 2, 3)));
    let bytes = b.save().unwrap();
    assert!(!Package::open(bytes.clone()).unwrap().names().iter().any(|n| n.contains("charts/")));
    has(&bytes, DRAWING, &[r#"<d:twoCellAnchor><d:from/><d:to/><d:pic/></d:twoCellAnchor></d:wsDr>"#]);
    assert!(!file(&bytes, TYPES).contains("charts/") && !file(&bytes, "xl/drawings/_rels/drawing1.xml.rels").contains("chart7"));
    b.undo();
    let packed = |b: Vec<u8>| Package::open(b).unwrap().packed();
    assert!(packed(b.save().unwrap()) == packed(Book::open(first).unwrap().save().unwrap()));
    // one that is not there, or not alone in its place
    for (chart, d) in [("b", drawing("twoCellAnchor", "<d:from/><d:to/>")), ("a", drawing("twoCellAnchor", r#"<d:from/><d:to/><c:chart xmlns:c="c" r:id="z"/>"#)), ("a", drawing("twoCellAnchor", "") + &drawing("twoCellAnchor", ""))] {
        let mut b = Book::open(with(&d)).unwrap();
        assert!(b.chart(0, &Chart::Put { chart: chart.into(), place: PLACE }, NOW).is_err() && b.chart(0, &Chart::Delete { chart: chart.into() }, NOW).is_err());
        assert!(!b.unsaved());
    }
}

#[test]
fn a_chart_stands_where_a_drawing_goes_in_a_sheet_and_follows_it() {
    // behind the page breaks, before the notes; beside the pictures that are there
    let mut b = Book::open(full()).unwrap();
    add(&mut b, area(0, 0, 3, 1), Kind::Columns).unwrap();
    let bytes = b.save().unwrap();
    assert_eq!(file(&bytes, SHEET).matches("<drawing").count(), 1);
    has(&bytes, DRAWING, &["<xdr:sp ", "<xdr:pic/>", "name=\"Chart 1\""]);
    let mut b = Book::open(book(&[("One", r#"<sheetData><row r="1"><c r="A1"><v>5</v></c></row></sheetData><pageMargins left="1"/><legacyDrawing r:id="v"/><extLst/>"#)], &[], "")).unwrap();
    add(&mut b, area(0, 0, 0, 0), Kind::Columns).unwrap();
    let sheet = file(&b.save().unwrap(), SHEET);
    let at = |s: &str| sheet.find(s).unwrap();
    assert!(at("<pageMargins") < at("<drawing") && at("<drawing") < at("<legacyDrawing"), "{sheet}");
    // rows put in take it along, and so does the sheet's new name
    let mut b = sales();
    add(&mut b, area(0, 0, 3, 1), Kind::Columns).unwrap();
    b.lines(crate::Lines { sheet: 0, columns: false, at: 0, count: 2, gone: false }, NOW).unwrap();
    b.tab(&crate::Tab::Rename { sheet: 0, name: "Bob's".into() }, NOW).unwrap();
    assert_eq!(drawn(&b, "xl/charts/chart1.xml"), [["'Bob''s'!$B$3", "'Bob''s'!$A$4:$A$6", "'Bob''s'!$B$4:$B$6"]]);
    has(&b.save().unwrap(), DRAWING, &["<xdr:row>3</xdr:row>"]);
}

#[test]
fn a_chart_that_can_t_be_is_refused_and_changes_nothing() {
    let mut b = sales();
    b.kept(b.mark());
    for (a, why) in [(area(0, 0, 0, 2), "no numbers"), (area(20, 0, 30, 3), "no numbers"), (area(20, 5, 20, 5), "no numbers"), (area(3, 0, 0, 0), "damaged")] {
        assert!(add(&mut b, a, Kind::Columns).unwrap_err().0.contains(why), "{a:?}");
    }
    let bad = |from, to| Place { from, to };
    for place in [bad((1, 0.0, 1, 0.0), (1, 0.0, 2, 0.0)), bad((1, 0.0, 3, 0.0), (2, 0.0, 2, 0.0)), bad((1, f64::NAN, 1, 0.0), (2, 0.0, 2, 0.0)), bad((1, -1.0, 1, 0.0), (2, 0.0, 2, 0.0)), bad((1, 0.0, 1, 0.0), (16_384, 0.0, 2, 0.0)), bad((1, 0.0, 1, 0.0), (2, 0.0, 1_048_576, 0.0)), bad((1, 1e300, 1, 0.0), (2, 0.0, 2, 0.0))] {
        assert!(b.chart(0, &Chart::Add { area: area(0, 0, 3, 1), kind: Kind::Pie, place }, NOW).is_err(), "{place:?}");
    }
    assert!(!b.unsaved());
    let locked = book(&[("One", r#"<sheetData><row r="1"><c r="A1"><v>5</v></c></row></sheetData><sheetProtection sheet="1"/>"#)], &[], "");
    assert!(add(&mut Book::open(locked).unwrap(), area(0, 0, 0, 0), Kind::Pie).unwrap_err().0.contains("protected"));
    // too many: columns, and rows
    let mut many = typed(&[]);
    many.set(0, &(0..300).map(|i| (i, i, "1".to_string())).collect::<Vec<_>>(), crate::Order::Mdy, NOW).unwrap();
    assert!(add(&mut many, area(0, 0, 299, 299), Kind::Lines).unwrap_err().0.contains("more than a chart"));
    many.set(0, &[(20_002, 0, "1".to_string())], crate::Order::Mdy, NOW).unwrap();
    assert!(add(&mut many, area(0, 0, 20_002, 0), Kind::Lines).unwrap_err().0.contains("more than a chart"));
    // a name that is XML, in a cell and of a sheet
    let mut b = sales();
    set(&mut b, 0, &[("B1", "</c:v><x a=\"&")]).unwrap();
    b.tab(&crate::Tab::Rename { sheet: 0, name: "<a>&\"b".into() }, NOW).unwrap();
    add(&mut b, area(0, 0, 3, 1), Kind::Ring).unwrap();
    has(&b.save().unwrap(), "xl/charts/chart1.xml", &["&lt;/c:v&gt;&lt;x a=&quot;&amp;", "'&lt;a&gt;&amp;&quot;b'!$B$1"]);
}

#[test]
fn libreoffice_draws_every_kind_from_its_cells() {
    let mut b = sales();
    let kinds = [Kind::Columns, Kind::Bars, Kind::Lines, Kind::Areas, Kind::Pie, Kind::Ring, Kind::Dots];
    for (i, kind) in kinds.into_iter().enumerate() {
        let top = i as u32 * 20;
        b.chart(0, &Chart::Add { area: area(0, 0, 3, 2), kind, place: Place { from: (4, 0.0, top, 0.0), to: (11, 0.0, top + 15, 0.0) } }, NOW).unwrap();
    }
    b.chart(0, &Chart::Put { chart: "rId7".into(), place: PLACE }, NOW).unwrap();
    b.chart(0, &Chart::Delete { chart: "rId6".into() }, NOW).unwrap();
    let Some(all) = converted(&b.save().unwrap(), "fods", "fods") else { eprintln!("LibreOffice is not installed: not looked at"); return };
    let count = |s: &str| all[0].matches(s).count();
    for (kind, n) in [("chart:class=\"chart:bar\"", 2), ("chart:class=\"chart:line\"", 1), ("chart:class=\"chart:area\"", 1), ("chart:class=\"chart:circle\"", 1), ("chart:class=\"chart:scatter\"", 1), ("chart:class=\"chart:ring\"", 0)] {
        assert_eq!(all[0].split("<chart:chart ").skip(1).filter(|c| c.split('>').next().unwrap().contains(kind)).count(), n, "{kind}");
    }
    assert!(count("chart:values-cell-range-address=\"Sheet1.B2:Sheet1.B4\"") + count("chart:values-cell-range-address=\"Sheet1.$B$2:.$B$4\"") + count("chart:values-cell-range-address=\"Sheet1.$B$2:Sheet1.$B$4\"") >= 5, "{}", all[0].split("<chart:series ").nth(1).unwrap_or("none").chars().take(300).collect::<String>());
}

/// A chart of every kind on each sheet of real workbooks, moved and taken out:
/// SHEETS_REAL=<folder> SHEETS_OUT=<folder> cargo test --release -p commonty-sheets real_ -- --nocapture
#[test]
fn real_workbooks_take_charts() {
    let Ok(dir) = std::env::var("SHEETS_REAL") else { return };
    let out = std::env::var("SHEETS_OUT").ok();
    let (mut done, mut back, mut refused) = (0, 0, std::collections::BTreeMap::<&str, usize>::new());
    for (i, f) in std::fs::read_dir(dir).unwrap().flatten().enumerate() {
        let name = f.file_name().to_string_lossy().into_owned();
        let bytes = std::fs::read(f.path()).unwrap_or_default();
        let Ok(mut b) = Book::open(bytes.clone()) else { continue };
        let kind = [Kind::Columns, Kind::Bars, Kind::Lines, Kind::Areas, Kind::Pie, Kind::Ring, Kind::Dots][i % 7];
        let mut any = Vec::new();
        for s in 0..b.sheets.len() {
            // the first cell with a number in it
            let at = b.sheets[s].columns.iter().enumerate().find_map(|(c, x)| x.rows.iter().zip(&x.cells).find(|(_, x)| matches!(x.value, crate::Value::Number(_))).map(|(r, _)| (*r, c as u32)));
            let Some((r, c)) = at else { continue };
            match b.chart(s, &Chart::Add { area: area(r, c, r, c), kind, place: PLACE }, NOW) {
                Ok((_, id)) => any.push((s, id.unwrap())),
                Err(e) => { *refused.entry(e.0).or_default() += 1; if e.0.contains("safely") { println!("LOST {name} {s}") } }
            }
        }
        if any.is_empty() { continue }
        done += any.len();
        match b.save() {
            Ok(new) => if let Some(out) = &out { std::fs::write(format!("{out}/{name}"), new).unwrap() },
            Err(e) => println!("NOT SAVED {name}: {}", e.0),
        }
        for (s, id) in any {
            let to = Place { from: (0, 0.0, 0, 0.0), to: (3, 0.0, 9, 0.0) };
            b.chart(s, &Chart::Put { chart: id.clone(), place: to }, NOW).unwrap();
            b.chart(s, &Chart::Delete { chart: id }, NOW).unwrap();
            back += 1;
        }
        // what is left is what was there, but for a drawing with nothing in it
        let (old, new) = (Package::open(bytes).unwrap().names(), Package::open(b.save().unwrap()).unwrap().names());
        let more: Vec<_> = new.difference(&old).filter(|n| !n.contains("drawing") && !n.contains("/_rels/")).collect();
        if !more.is_empty() || old.difference(&new).any(|n| !n.contains("calcchain")) { println!("LEFT {name}: {more:?} {:?}", old.difference(&new).collect::<Vec<_>>()) }
    }
    println!("DONE {done}, taken out {back}, refused {refused:?}");
}
