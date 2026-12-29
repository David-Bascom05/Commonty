use crate::package::Package;
use crate::recast::{recast, titled};
use crate::shift_tests::file;
use crate::tests::{converted, set, NOW};
use crate::tree::Node;
use crate::{empty, Area, Book, Chart, Kind, Place};

const FILE: &str = "xl/charts/chart1.xml";
const PLACE: Place = Place { from: (4, 0.0, 1, 0.0), to: (11, 0.0, 16, 0.0) };
const KINDS: [Kind; 7] = [Kind::Columns, Kind::Bars, Kind::Lines, Kind::Areas, Kind::Pie, Kind::Ring, Kind::Dots];

fn sales(kind: Kind) -> Book {
    let mut b = Book::open(empty().unwrap()).unwrap();
    set(&mut b, 0, &[("A1", "Month"), ("B1", "In"), ("C1", "Out"), ("A2", "Jan"), ("B2", "10"), ("C2", "4"), ("A3", "Feb"), ("B3", "30"), ("C3", "6"), ("A4", "Mar"), ("B4", "20"), ("C4", "5")]).unwrap();
    b.chart(0, &Chart::Add { area: Area { top: 0, left: 0, bottom: 3, right: 2 }, kind, place: PLACE }, NOW).unwrap();
    b
}
fn chart(b: &Book) -> String {
    file(&b.save().unwrap(), FILE)
}
fn title(b: &mut Book, text: &str) -> Result<bool, crate::Refused> {
    b.chart(0, &Chart::Title { chart: "rId1".into(), text: text.into() }, NOW).map(|c| c.0.file.is_some())
}
fn kind(b: &mut Book, kind: Kind) -> Result<bool, crate::Refused> {
    b.chart(0, &Chart::Kind { chart: "rId1".into(), kind }, NOW).map(|c| c.0.file.is_some())
}

/// What stands in an element, in the order of the format (ECMA-376, part 1, 21.2):
/// Excel calls a file broken that has it otherwise
fn order(of: &str, within: &str) -> &'static [&'static str] {
    match (of, within) {
        ("chart", _) => &["title", "autoTitleDeleted", "pivotFmts", "view3D", "floor", "sideWall", "backWall", "plotArea", "legend", "plotVisOnly", "dispBlanksAs", "showDLblsOverMax", "extLst"],
        ("title", _) => &["tx", "layout", "overlay", "spPr", "txPr", "extLst"],
        ("rich" | "txPr", _) => &["bodyPr", "lstStyle", "p"],
        ("legend", _) => &["legendPos", "legendEntry", "layout", "overlay", "spPr", "txPr", "extLst"],
        ("plotArea", _) => &["layout", "barChart", "lineChart", "areaChart", "pieChart", "doughnutChart", "scatterChart", "bar3DChart", "valAx", "catAx", "dateAx", "dTable", "spPr", "extLst"],
        ("barChart", _) => &["barDir", "grouping", "varyColors", "ser", "dLbls", "gapWidth", "overlap", "serLines", "axId", "extLst"],
        ("lineChart", _) => &["grouping", "varyColors", "ser", "dLbls", "dropLines", "hiLowLines", "upDownBars", "marker", "smooth", "axId", "extLst"],
        ("areaChart", _) => &["grouping", "varyColors", "ser", "dLbls", "dropLines", "axId", "extLst"],
        ("pieChart", _) => &["varyColors", "ser", "dLbls", "firstSliceAng", "extLst"],
        ("doughnutChart", _) => &["varyColors", "ser", "dLbls", "firstSliceAng", "holeSize", "extLst"],
        ("scatterChart", _) => &["scatterStyle", "varyColors", "ser", "dLbls", "axId", "extLst"],
        ("ser", "barChart") => &["idx", "order", "tx", "spPr", "invertIfNegative", "pictureOptions", "dPt", "dLbls", "trendline", "errBars", "cat", "val", "shape", "extLst"],
        ("ser", "lineChart") => &["idx", "order", "tx", "spPr", "marker", "dPt", "dLbls", "trendline", "errBars", "cat", "val", "smooth", "extLst"],
        ("ser", "areaChart") => &["idx", "order", "tx", "spPr", "pictureOptions", "dPt", "dLbls", "trendline", "errBars", "cat", "val", "extLst"],
        ("ser", "pieChart" | "doughnutChart") => &["idx", "order", "tx", "spPr", "explosion", "dPt", "dLbls", "cat", "val", "extLst"],
        ("ser", "scatterChart") => &["idx", "order", "tx", "spPr", "marker", "dPt", "dLbls", "trendline", "errBars", "xVal", "yVal", "smooth", "extLst"],
        ("dLbls", _) => &["dLbl", "delete", "numFmt", "spPr", "txPr", "dLblPos", "showLegendKey", "showVal", "showCatName", "showSerName", "showPercent", "showBubbleSize", "separator", "showLeaderLines", "leaderLines", "extLst"],
        ("catAx", _) => &["axId", "scaling", "delete", "axPos", "majorGridlines", "minorGridlines", "title", "numFmt", "majorTickMark", "minorTickMark", "tickLblPos", "spPr", "txPr", "crossAx", "crosses", "crossesAt", "auto", "lblAlgn", "lblOffset", "tickLblSkip", "tickMarkSkip", "noMultiLvlLbl", "extLst"],
        ("dateAx", _) => &["axId", "scaling", "delete", "axPos", "majorGridlines", "minorGridlines", "title", "numFmt", "majorTickMark", "minorTickMark", "tickLblPos", "spPr", "txPr", "crossAx", "crosses", "crossesAt", "auto", "lblOffset", "baseTimeUnit", "majorUnit", "majorTimeUnit", "minorUnit", "minorTimeUnit", "extLst"],
        ("valAx", _) => &["axId", "scaling", "delete", "axPos", "majorGridlines", "minorGridlines", "title", "numFmt", "majorTickMark", "minorTickMark", "tickLblPos", "spPr", "txPr", "crossAx", "crosses", "crossesAt", "crossBetween", "majorUnit", "minorUnit", "dispUnits", "extLst"],
        _ => &[],
    }
}
fn ordered(xml: &str) -> Result<(), String> {
    let root = xml.split("hartSpace").nth(1).and_then(|x| x.split('>').next()).unwrap_or("");
    if ["xmlns=", "xmlns:c=", "xmlns:a="].iter().any(|n| root.matches(n).count() > 1) {
        return Err(format!("a name said twice: {root}"));
    }
    fn one(n: &Node, within: &str) -> Result<(), String> {
        let (known, mut last) = (order(n.tag.name, within), 0);
        for k in &n.kids {
            if !known.is_empty() {
                let at = known.iter().position(|x| *x == k.tag.name).ok_or(format!("{} in {} of {within}", k.tag.name, n.tag.name))?;
                // (axes stand in any order)
                let axis = k.tag.name.ends_with("Ax");
                if at < last && !axis {
                    return Err(format!("{} too late in {} of {within}", k.tag.name, n.tag.name));
                }
                last = last.max(at);
            }
            one(k, n.tag.name)?;
        }
        Ok(())
    }
    Node::read(xml, "").map_err(|e| e.0)?.iter().try_for_each(|n| one(n, ""))
}
// what each series draws, as its file says it
fn cells(xml: &str) -> Vec<String> {
    xml.split("<c:f>").skip(1).map(|x| x.split("</c:f>").next().unwrap().to_string()).collect()
}

#[test]
fn a_chart_is_drawn_as_every_other_kind_from_the_same_cells() {
    for from in KINDS.into_iter().filter(|k| *k != Kind::Pie) {
        let mut b = sales(from);
        let was = chart(&b);
        assert!(!kind(&mut b, from).unwrap(), "{from:?} is one");
        for to in KINDS.into_iter().filter(|k| *k != from) {
            assert!(kind(&mut b, to).unwrap());
            let new = chart(&b);
            ordered(&new).unwrap_or_else(|e| panic!("{from:?} to {to:?}: {e}"));
            assert_eq!(cells(&new), cells(&was), "{from:?} to {to:?}");
            assert_eq!(new.matches("Ax>").count() / 2, if matches!(to, Kind::Pie | Kind::Ring) { 0 } else { 2 }, "{from:?} to {to:?}");
            b.undo();
            assert_eq!(chart(&b), was);
        }
        // one after the other, and back to it
        for to in KINDS.into_iter().chain([from]) {
            kind(&mut b, to).unwrap();
            ordered(&chart(&b)).unwrap();
        }
        assert_eq!(cells(&chart(&b)), cells(&was));
    }
}

const RICH: &str = r##"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:title><c:tx><c:rich><a:bodyPr rot="0"/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="1800"/></a:pPr><a:r><a:rPr b="1"/><a:t>Old</a:t></a:r><a:r><a:t> one</a:t></a:r></a:p></c:rich></c:tx><c:layout><c:manualLayout/></c:layout><c:overlay val="1"/></c:title><c:autoTitleDeleted val="0"/><c:view3D/><c:floor/><c:plotArea><c:layout/><c:bar3DChart><c:barDir val="col"/><c:grouping val="clustered"/><c:ser><c:idx val="7"/><c:order val="0"/><c:tx><c:v>S</c:v></c:tx><c:spPr><a:solidFill><a:srgbClr val="123456"/></a:solidFill><a:ln><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill></a:ln></c:spPr><c:invertIfNegative val="0"/><c:dLbls><c:dLblPos val="outEnd"/><c:showVal val="1"/><c:showLeaderLines val="0"/></c:dLbls><c:cat><c:strRef><c:f>A!$A$1</c:f></c:strRef></c:cat><c:val><c:numRef><c:f>A!$B$1</c:f></c:numRef></c:val></c:ser><c:axId val="5"/><c:axId val="6"/><c:axId val="0"/></c:bar3DChart><c:catAx><c:axId val="5"/><c:scaling/><c:delete val="0"/><c:axPos val="b"/><c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:t>Months</a:t></a:r></a:p></c:rich></c:tx></c:title><c:crossAx val="6"/></c:catAx><c:valAx><c:axId val="6"/><c:scaling><c:max val="50"/></c:scaling><c:axPos val="l"/><c:title><c:tx><c:rich><a:bodyPr rot="-5400000" vert="horz"/><a:p/></c:rich></c:tx><c:layout><c:manualLayout/></c:layout></c:title><c:numFmt formatCode="0%" sourceLinked="0"/><c:crossAx val="5"/><c:crossBetween val="between"/></c:valAx><c:spPr/></c:plotArea><c:legend><c:legendPos val="r"/><c:legendEntry><c:idx val="0"/><c:delete val="1"/></c:legendEntry></c:legend><c:plotVisOnly val="1"/></c:chart><c:extLst/></c:chartSpace>"##;

#[test]
fn colors_labels_and_axes_stay_where_both_kinds_have_them() {
    let has = |xml: &str, parts: &[&str], not: &[&str]| {
        ordered(xml).unwrap();
        for p in parts { assert!(xml.contains(p), "{p}\n{xml}") }
        for p in not { assert!(!xml.contains(p), "{p} is there\n{xml}") }
    };
    let lines = recast(RICH, Kind::Lines).unwrap().unwrap();
    has(&lines, &[r#"cap="rnd"><a:solidFill><a:srgbClr val="123456"/>"#, r#"<c:showVal val="1"/>"#, "Months", r#"<c:max val="50"/>"#, r#"formatCode="0%""#, r#"rot="-5400000""#, "legendEntry", r#"<c:axId val="5"/><c:axId val="6"/></c:lineChart>"#], &["view3D", "floor", "dLblPos", "showLeaderLines", "3DChart"]);
    // lying, what stood at the side stands below, and its title with it
    let bars = recast(RICH, Kind::Bars).unwrap().unwrap();
    has(&bars, &[r#"<c:barDir val="bar"/>"#, r#"<c:axId val="5"/><c:scaling/><c:delete val="0"/><c:axPos val="l"/>"#, r#"<c:axPos val="b"/><c:title><c:tx><c:rich><a:bodyPr/><a:p/></c:rich></c:tx></c:title>"#], &["rot=\"-5"]);
    let dots = recast(&lines, Kind::Dots).unwrap().unwrap();
    has(&dots, &["<c:xVal><c:strRef><c:f>A!$A$1</c:f>", "<c:yVal><c:numRef>", "Months", "midCat", r#"<c:size val="5"/><c:spPr><a:solidFill><a:srgbClr val="123456"/>"#], &["catAx", "between", "<c:cat>"]);
    let pie = recast(RICH, Kind::Pie).unwrap().unwrap();
    has(&pie, &["<c:pieChart>", r#"<c:legendPos val="r"/>"#], &["Ax>", "axId", "123456", "legendEntry"]);
    has(&recast(&dots, Kind::Areas).unwrap().unwrap(), &["<c:catAx>", "Months", r#"<c:spPr><a:solidFill><a:srgbClr val="123456"/>"#], &["xVal", "smooth"]);
}

#[test]
fn a_title_is_given_in_the_look_of_the_one_before_and_taken_off() {
    let new = titled(RICH, " Sales & <more>\n2026 ").unwrap().unwrap();
    ordered(&new).unwrap();
    assert!(new.contains(r#"<c:title><c:tx><c:rich><a:bodyPr rot="0"/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="1800"/></a:pPr><a:r><a:rPr b="1"/><a:t>Sales &amp; &lt;more&gt; 2026</a:t></a:r></a:p></c:rich></c:tx><c:layout><c:manualLayout/></c:layout><c:overlay val="1"/></c:title><c:autoTitleDeleted val="0"/><c:view3D/>"#), "{new}");
    assert_eq!(titled(&new, "Sales & <more> 2026").unwrap(), None);
    let none = titled(&new, "  ").unwrap().unwrap();
    assert!(none.contains(r#"<c:chart><c:autoTitleDeleted val="1"/><c:view3D/>"#));
    assert!(titled(RICH, &"x".repeat(256)).unwrap_err().0.contains("255"));
    // one that was the name of the series, its look beside it
    let own = RICH.replacen(&RICH[RICH.find("<c:title>").unwrap()..RICH.find("<c:autoTitle").unwrap()], r#"<c:title><c:overlay val="0"/><c:txPr><a:bodyPr/><a:p><a:pPr><a:defRPr sz="900"/></a:pPr><a:endParaRPr lang="en"/></a:p></c:txPr></c:title>"#, 1);
    let new = titled(&own, "Now").unwrap().unwrap();
    assert!(new.contains(r#"<a:p><a:pPr><a:defRPr sz="900"/></a:pPr><a:r><a:t>Now</a:t></a:r></a:p></c:rich></c:tx><c:overlay val="0"/></c:title>"#) && !new.contains("txPr"), "{new}");
    // in the workbook, and back
    let mut b = sales(Kind::Columns);
    let was = chart(&b);
    assert!(title(&mut b, "Two").unwrap() && chart(&b).contains("<a:t>Two</a:t>") && !title(&mut b, "Two").unwrap());
    b.undo();
    assert_eq!(chart(&b), was);
}

#[test]
fn charts_said_with_other_names_are_changed_too_and_odd_ones_refused() {
    // no name of ours is said: a program that writes it as the usual one
    let plain = r#"<chartSpace xmlns="http://schemas.openxmlformats.org/drawingml/2006/chart"><chart><plotArea><barChart><barDir val="col"/><ser><idx val="0"/><order val="0"/><val><numRef><f>A!$B$1</f></numRef></val></ser><axId val="1"/><axId val="2"/></barChart><catAx><axId val="1"/><axPos val="b"/></catAx><valAx><axId val="2"/><axPos val="l"/></valAx></plotArea></chart></chartSpace>"#;
    let new = recast(plain, Kind::Lines).unwrap().unwrap();
    assert!(new.starts_with("<chartSpace xmlns=") && new.contains(r#"xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart""#) && new.contains(r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#), "{new}");
    ordered(&new).unwrap();
    assert!(titled(plain, "T").unwrap().unwrap().contains("<a:t>T</a:t>"));
    let strict = plain.replace("http://schemas.openxmlformats.org/drawingml/2006/", "http://purl.oclc.org/ooxml/drawingml/");
    let new = recast(&strict, Kind::Pie).unwrap().unwrap();
    assert!(new.contains(r#"xmlns:c="http://purl.oclc.org/ooxml/drawingml/chart""#) && !new.contains("schemas.openxmlformats"), "{new}");
    // names that mean something else, two kinds in one, two scales, and one not known here
    assert!(recast(&plain.replace("<chartSpace ", r#"<chartSpace xmlns:a="else" "#), Kind::Pie).is_err());
    let two = plain.replace("<catAx>", r#"<lineChart><ser/></lineChart><catAx>"#);
    assert!(recast(&two, Kind::Pie).unwrap_err().0.contains("several kinds"));
    assert!(recast(&plain.replace("<catAx>", "<valAx/><catAx>"), Kind::Pie).unwrap_err().0.contains("several kinds"));
    assert!(recast(&plain.replace("barChart", "radarChart"), Kind::Pie).unwrap_err().0.contains("this kind"));
    for bad in ["", "<x/>", "<chartSpace/>", "<chartSpace><chart/></chartSpace>", "<chartSpace><chart><plotArea/></chart></chartSpace>", "<chartSpace><chart>"] {
        assert!(recast(bad, Kind::Pie).is_err(), "{bad}");
    }
    let mut b = sales(Kind::Pie);
    assert!(b.chart(0, &Chart::Title { chart: "rId9".into(), text: "x".into() }, NOW).is_err());
}

#[test]
fn libreoffice_draws_a_chart_of_another_kind_with_its_title() {
    for (to, class, title_) in [(Kind::Lines, "chart:line", "First & <second>"), (Kind::Ring, "chart:ring", "Ring"), (Kind::Dots, "chart:scatter", "Dots")] {
        let mut b = sales(Kind::Bars);
        kind(&mut b, to).unwrap();
        title(&mut b, title_).unwrap();
        let Some(all) = converted(&b.save().unwrap(), "fods", "fods") else { eprintln!("LibreOffice is not installed: not looked at"); return };
        let said = title_.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        assert!(all[0].contains(&format!("chart:class=\"{class}\"")) && all[0].contains(&format!("<text:p>{said}</text:p>")), "{to:?}: {}", all[0].split("<chart:title").nth(1).unwrap_or("no title").chars().take(300).collect::<String>());
    }
}

/// SHEETS_REAL=<folder> SHEETS_OUT=<folder> cargo test -p commonty-sheets real_ -- --nocapture
#[test]
fn real_charts_are_drawn_as_every_other_kind() {
    let Ok(dir) = std::env::var("SHEETS_REAL") else { return };
    let out = std::env::var("SHEETS_OUT").ok();
    let (mut done, mut odd, mut refused) = (0, 0, std::collections::BTreeMap::<&str, usize>::new());
    for (i, f) in std::fs::read_dir(dir).unwrap().flatten().enumerate() {
        let name = f.file_name().to_string_lossy().into_owned();
        let bytes = std::fs::read(f.path()).unwrap_or_default();
        let Ok(p) = Package::open(bytes.clone()) else { continue };
        for n in p.names().iter().filter(|n| n.starts_with("xl/charts/chart") && n.ends_with(".xml")) {
            let Ok(xml) = p.text(n) else { continue };
            // (some say it otherwise themselves, or are of a kind that stays)
            let flat = xml.replace("3DChart", "Chart");
            let usual = ordered(&flat).is_ok();
            odd += usize::from(!usual);
            for to in KINDS {
                match recast(&xml, to) {
                    Ok(Some(new)) => {
                        done += 1;
                        if let (true, Err(e)) = (usual, ordered(&new)) { println!("ORDER {name} {n} {to:?}: {e}") }
                        // (those of points left out go: only of what is drawn)
                        if cells(&new).is_empty() && !cells(&xml).is_empty() { println!("CELLS {name} {n} {to:?}") }
                    }
                    Ok(None) => {}
                    Err(e) => *refused.entry(e.0).or_default() += 1,
                }
            }
            if let (true, Err(e)) = (usual, titled(&flat, "Another").map_err(|e| e.0.to_string()).and_then(|x| ordered(&x.unwrap()))) { println!("TITLE {name} {n}: {e}") }
        }
        // and one in its workbook
        let Ok(mut b) = Book::open(bytes) else { continue };
        let mut any = false;
        for s in 0..b.sheets.len() {
            for id in 1..4 {
                let chart = format!("rId{id}");
                any |= b.chart(s, &Chart::Kind { chart: chart.clone(), kind: KINDS[i % 7] }, NOW).is_ok();
                any |= b.chart(s, &Chart::Title { chart, text: format!("Title {i}") }, NOW).is_ok();
            }
        }
        if let (true, Some(out), Ok(new)) = (any, &out, b.save()) { std::fs::write(format!("{out}/{name}"), new).unwrap() }
    }
    println!("DONE {done}, odd before {odd}, refused {refused:?}");
}
