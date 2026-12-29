//! Charts: one made of the cells chosen, put elsewhere, given another size, and
//! taken out. In the package only what says a chart is written, no cell; the
//! page reads the file anew and draws it (app/web/shared/preview/read/chart.js)
use crate::book::{Book, Changed};
use crate::follow::before;
use crate::formula::{letters, Area};
use crate::load::{links, of_kind};
use crate::package::Package;
use crate::recast::{recast, titled};
use crate::save::{without, TYPES};
use crate::shift::HELD;
use crate::tabs::{reached, rels_of, within};
use crate::tree::{changed, Do, Node};
use crate::xml::{escaped, Tags};
use crate::{Refused, Value, DAMAGED};
use std::collections::BTreeMap;

const LOST: Refused = Refused("This can't be done safely here: read again, a cell was not the same. Nothing was changed.");
const LOCKED: Refused = Refused("The sheet is protected in Excel, so its charts can't be changed here.");
pub(crate) const NONE: Refused = Refused("This chart can't be changed here. Open the file in Excel to change it.");
const NOTHING: Refused = Refused("There are no numbers here to draw. Choose the cells with the numbers first.");
/// of one series, and series: as many as are drawn here, and as Excel takes
const ROWS: u32 = 20_000;
const SERIES: usize = 255;
/// of the file's lengths to a px
const EMU: f64 = 9525.0;
pub(crate) const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const OF: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const DRAWN: &str = "http://schemas.openxmlformats.org/drawingml/2006/";
/// what stands behind a drawing in a sheet
const AFTER: [&str; 9] = ["legacyDrawing", "legacyDrawingHF", "drawingHF", "picture", "oleObjects", "controls", "webPublishItems", "tableParts", "extLst"];
const ANCHORS: [&str; 3] = ["twoCellAnchor", "oneCellAnchor", "absoluteAnchor"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Columns,
    Bars,
    Lines,
    /// one on the other
    Areas,
    Pie,
    Ring,
    /// the first column across, the others up
    Dots,
}

/// Where a corner is: a column and px into it, a row and px into it
pub type Corner = (u32, f64, u32, f64);
/// Two corners of a chart, the first above and to the left
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub from: Corner,
    pub to: Corner,
}

/// What is done to a chart of a sheet. One that is there goes by its name in
/// the file, as the page reads it
#[derive(Clone, Debug, PartialEq)]
pub enum Chart {
    Add { area: Area, kind: Kind, place: Place },
    Put { chart: String, place: Place },
    Delete { chart: String },
    /// other words above it; none: no title
    Title { chart: String, text: String },
    /// drawn otherwise, from the same cells
    Kind { chart: String, kind: Kind },
}

fn cells(a: Area) -> impl Iterator<Item = (u32, u32)> {
    (a.top..=a.bottom).flat_map(move |r| (a.left..=a.right).map(move |c| (r, c)))
}

/// What is drawn of an area: its series, each a line of cells, their names and
/// what stands along the axis
struct Drawn {
    series: Vec<Area>,
    names: Vec<Option<(u32, u32)>>,
    along: Option<Area>,
}

/// The files of a package as they are to be
pub(crate) struct Files<'a> {
    pub(crate) p: &'a Package,
    pub(crate) out: BTreeMap<String, Option<String>>,
    pub(crate) fresh: BTreeMap<String, String>,
}
impl Files<'_> {
    pub(crate) fn text(&self, name: &str) -> Result<Option<String>, Refused> {
        Ok(match (self.fresh.get(name), self.out.get(name)) {
            (Some(t), _) => Some(t.clone()),
            (_, Some(t)) => t.clone(),
            _ if self.p.has(name) => Some(self.p.text(name)?),
            _ => None,
        })
    }
    pub(crate) fn put(&mut self, name: &str, text: String) {
        if self.p.has(name) { drop(self.out.insert(name.into(), Some(text))) } else { drop(self.fresh.insert(name.into(), text)) }
    }
    /// A file that is not there yet: `xl/charts/chart3.xml`
    pub(crate) fn free(&self, before: &str, end: &str) -> Result<String, Refused> {
        (1..).map(|n| format!("{before}{n}.{end}")).find(|f| !self.p.has(f) && !self.p.has(&rels_of(f)) && !self.fresh.contains_key(f)).ok_or(DAMAGED)
    }
    /// `to` as something `of` uses, and what it is called there
    pub(crate) fn related(&mut self, of: &str, kind: &str, to: &str, strict: bool) -> Result<String, Refused> {
        let rels = rels_of(of);
        let had = self.text(&rels)?.unwrap_or_else(|| format!("{HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"/>"));
        let id = (1..).map(|n| format!("rId{n}")).find(|i| !had.contains(&format!("\"{i}\"")) && !had.contains(&format!("'{i}'"))).ok_or(DAMAGED)?;
        let kind = spaces(&format!("{OF}/{kind}"), strict);
        let new = within(&had, &|x| format!("<{x}Relationship Id=\"{id}\" Type=\"{kind}\" Target=\"/{to}\"/>"))?;
        self.put(&rels, new);
        Ok(id)
    }
    pub(crate) fn is_a(&mut self, name: &str, kind: &str) -> Result<(), Refused> {
        let had = self.text(TYPES)?.ok_or(DAMAGED)?;
        self.put(TYPES, within(&had, &|x| format!("<{x}Override PartName=\"/{name}\" ContentType=\"application/vnd.openxmlformats-officedocument.{kind}+xml\"/>"))?);
        Ok(())
    }
}

/// XML of ours in the names of the strict kind of file, which has others
pub(crate) fn spaces(xml: &str, strict: bool) -> String {
    if strict { xml.replace(DRAWN, "http://purl.oclc.org/ooxml/drawingml/").replace(OF, "http://purl.oclc.org/ooxml/officeDocument/relationships") } else { xml.into() }
}

impl Place {
    fn is_real(&self) -> bool {
        let corner = |(c, x, r, y): Corner| c < 16_384 && r < 1_048_576 && [x, y].iter().all(|n| (0.0..=10_000.0).contains(n));
        let before = |a: (u32, f64), b: (u32, f64)| a.0 < b.0 || a.0 == b.0 && a.1 < b.1;
        corner(self.from) && corner(self.to) && before((self.from.0, self.from.1), (self.to.0, self.to.1)) && before((self.from.2, self.from.3), (self.to.2, self.to.3))
    }
    /// As a drawing says it, `p` before each name
    fn said(&self, p: &str) -> String {
        let one = |n: &str, (c, x, r, y): Corner| {
            let far = |n: f64| (n * EMU).round() as i64;
            format!("<{p}{n}><{p}col>{c}</{p}col><{p}colOff>{}</{p}colOff><{p}row>{r}</{p}row><{p}rowOff>{}</{p}rowOff></{p}{n}>", far(x), far(y))
        };
        one("from", self.from) + &one("to", self.to)
    }
}

// all anchors in a drawing, also those within another element
fn anchors<'a, 'b>(all: &'b [Node<'a>], out: &mut Vec<&'b Node<'a>>) {
    for n in all {
        if ANCHORS.contains(&n.tag.name) { out.push(n) } else { anchors(&n.kids, out) }
    }
}
// the charts in an anchor: what each is called
fn charts(n: &Node, out: &mut Vec<String>) {
    if n.tag.name == "chart" {
        out.extend(n.tag.attr("id").map(Into::into));
    }
    for k in &n.kids {
        charts(k, out);
    }
}
/// Where the anchor of this one chart begins in its drawing, if it has it alone
fn anchor_of(xml: &str, chart: &str) -> Result<usize, Refused> {
    let (all, mut found) = (Node::read(xml, "")?, Vec::new());
    anchors(&all, &mut found);
    let mut its = found.iter().filter_map(|n| {
        let mut had = Vec::new();
        charts(n, &mut had);
        had.iter().any(|c| c == chart).then_some((n.tag.from, had.len()))
    });
    match (its.next(), its.next()) {
        (Some((at, 1)), None) => Ok(at),
        _ => Err(NONE),
    }
}

impl Book {
    /// A chart made, put elsewhere or taken out; and what one made is called.
    /// The page reads the file of `Changed` anew
    pub fn chart(&mut self, sheet: usize, what: &Chart, now: f64) -> Result<(Changed, Option<String>), Refused> {
        let s = self.sheets.get(sheet).ok_or(DAMAGED)?;
        let file = s.file.clone().ok_or(DAMAGED)?;
        if s.locked {
            return Err(LOCKED);
        }
        if let Chart::Add { place, .. } | Chart::Put { place, .. } = what {
            if !place.is_real() {
                return Err(DAMAGED);
            }
        }
        let mid = Book::open(self.bytes()?).map_err(|_| LOST)?;
        let strict = mid.package.text(&mid.main)?.contains("http://purl.oclc.org/ooxml/spreadsheetml/main");
        let mut f = Files { p: &mid.package, out: BTreeMap::new(), fresh: BTreeMap::new() };
        let drawing = of_kind(&links(f.p, &file)?, "drawing").filter(|d| f.p.has(d));
        let (at, made) = match what {
            Chart::Add { area, kind, place } => {
                // (told from the cells as they are here: what is not worked out is no number)
                let (area, drawn) = self.to_draw(sheet, *area, *kind)?;
                let xml = self.chart_file(sheet, &drawn, *kind);
                let id = added(&mut f, &file, drawing, &spaces(&xml, strict), *place, strict)?;
                ((sheet, area.top, area.left), Some(id))
            }
            Chart::Put { chart, place } => {
                let d = drawing.ok_or(NONE)?;
                let xml = f.p.text(&d)?;
                let at = anchor_of(&xml, chart)?;
                f.put(&d, put(&xml, at, *place)?);
                ((sheet, place.from.2, place.from.0), None)
            }
            Chart::Title { chart, .. } | Chart::Kind { chart, .. } => {
                let d = drawing.ok_or(NONE)?;
                let at = spot(&f.p.text(&d)?, chart)?;
                let name = links(f.p, &d)?.get(chart).filter(|(k, n)| k == "chart" && f.p.has(n)).ok_or(NONE)?.1.clone();
                let xml = f.p.text(&name)?;
                let new = match what {
                    Chart::Title { text, .. } => titled(&xml, text)?,
                    Chart::Kind { kind, .. } => recast(&xml, *kind)?,
                    _ => None,
                };
                let Some(new) = new else { return Ok((self.told(&[]), None)) };
                f.put(&name, new);
                ((sheet, at.0, at.1), None)
            }
            Chart::Delete { chart } => {
                let d = drawing.ok_or(NONE)?;
                let at = gone(&mut f, &d, chart)?;
                ((sheet, at.0, at.1), None)
            }
        };
        let bytes = f.p.grown(&f.out, &f.fresh)?;
        let mut new = Book::open(bytes).map_err(|_| LOST)?;
        if !mid.has_the_cells_of(&new) {
            return Err(LOST);
        }
        self.carry(&mut new, Default::default(), &Some, now)?;
        self.became(new, at);
        while self.held_cells() > HELD && self.forget() {}
        Ok((self.whole(Some(at)), made))
    }

    /// What of the cells chosen is drawn, as Excel takes it: a first row of
    /// words names the series, a first column of words or days stands along the
    /// axis; what there is more of, rows or columns, goes along it
    fn to_draw(&self, sheet: usize, chosen: Area, kind: Kind) -> Result<(Area, Drawn), Refused> {
        let s = &self.sheets[sheet];
        if !chosen.is_real() {
            return Err(DAMAGED);
        }
        let mut a = if chosen.top == chosen.bottom && chosen.left == chosen.right { self.block(sheet, chosen.top, chosen.left).map(|b| b.area).ok_or(NOTHING)? } else { chosen };
        let value = |r: u32, c: u32| s.get(r, c).map_or(&Value::Empty, |x| &x.value);
        // up to the last cells with something in them; a border of empty ones is not drawn
        let full = |r: u32, c: u32| *value(r, c) != Value::Empty;
        let (mut rows, mut columns) = ((u32::MAX, 0), (u32::MAX, 0));
        for (c, x) in s.columns.iter().enumerate().map(|(c, x)| (c as u32, x)).filter(|(c, _)| (a.left..=a.right).contains(c)) {
            for (r, x) in x.rows.iter().zip(&x.cells).filter(|(r, _)| (a.top..=a.bottom).contains(*r)) {
                if x.value != Value::Empty {
                    (rows, columns) = ((rows.0.min(*r), rows.1.max(*r)), (columns.0.min(c), columns.1.max(c)));
                }
            }
        }
        if rows.0 == u32::MAX {
            return Err(NOTHING);
        }
        a = Area { top: rows.0, left: columns.0, bottom: rows.1, right: columns.1 };
        let number = |r: u32, c: u32| matches!(value(r, c), Value::Number(_));
        let day = |r: u32, c: u32| number(r, c) && self.styles.is_day(self.styles.format(s.style(r, c)));
        let (tall, wide) = (a.bottom - a.top + 1, a.right - a.left + 1);
        if tall.min(wide) as usize > SERIES + 1 || tall.max(wide) > ROWS + 1 {
            return Err(Refused("That is more than a chart can show: 20,000 rows and 255 columns at most."));
        }
        // years are what a chart goes along, though Excel draws them as numbers
        let years = |all: &[(u32, u32)]| {
            let of: Vec<f64> = all.iter().filter_map(|(r, c)| if let Value::Number(n) = value(*r, *c) { Some(*n) } else { None }).collect();
            of.len() == all.len() && of.len() > 1 && of.iter().all(|n| (1900.0..=2100.0).contains(n)) && of.windows(2).all(|w| w[1] - w[0] == 1.0)
        };
        let bare = !full(a.top, a.left);
        let names = |all: Vec<(u32, u32)>| bare || all.iter().any(|(r, c)| full(*r, *c) && (!number(*r, *c) || day(*r, *c))) || years(&all);
        let head = tall > 1 && names((a.left + u32::from(wide > 1)..=a.right).map(|c| (a.top, c)).collect());
        let side = wide > 1 && ((kind == Kind::Dots && wide <= tall) || names((a.top + u32::from(head)..=a.bottom).map(|r| (r, a.left)).collect()));
        let (top, left) = (a.top + u32::from(head), a.left + u32::from(side));
        let down = a.bottom + 1 - top >= a.right + 1 - left;
        let line = |i: u32| if down { Area { top, left: i, bottom: a.bottom, right: i } } else { Area { top: i, left, bottom: i, right: a.right } };
        let mut out = Drawn { series: Vec::new(), names: Vec::new(), along: None };
        for i in if down { left..=a.right } else { top..=a.bottom } {
            let l = line(i);
            // (a column of notes beside the numbers is none)
            if !cells(l).any(|(r, c)| number(r, c)) {
                continue;
            }
            out.series.push(l);
            out.names.push(if down { head.then_some((a.top, i)) } else { side.then_some((i, a.left)) }.filter(|(r, c)| full(*r, *c)));
        }
        if out.series.is_empty() {
            return Err(NOTHING);
        }
        // days beside the words are labels too, no amount: 46,000 of them would flatten the rest
        if side {
            let days: Vec<bool> = out.series.iter().map(|l| !cells(*l).any(|(r, c)| number(r, c) && !day(r, c))).collect();
            if days.contains(&false) {
                let mut at = days.iter();
                out.series.retain(|_| at.next() == Some(&false));
                at = days.iter();
                out.names.retain(|_| at.next() == Some(&false));
            }
        }
        // a pie has one
        if kind == Kind::Pie {
            out.series.truncate(1);
        }
        out.along = match (down, head, side) {
            (true, _, true) => Some(line(a.left)),
            (false, true, _) => Some(line(a.top)),
            _ => None,
        };
        Ok((a, out))
    }

    /// The chart's own file. What its cells hold is in it too, for programs that
    /// show a chart and work nothing out
    fn chart_file(&self, sheet: usize, d: &Drawn, kind: Kind) -> String {
        let s = &self.sheets[sheet];
        let place = |r: u32, c: u32| format!("${}${}", letters(c), r + 1);
        let name = |a: Area| {
            let (from, to) = (place(a.top, a.left), place(a.bottom, a.right));
            escaped(&format!("{}{}", before(&s.name), if from == to { from } else { format!("{from}:{to}") }))
        };
        // (one that is out of date has nothing to say)
        let value = |r, c| s.get(r, c).filter(|x| !x.stale).map_or(&Value::Empty, |x| &x.value);
        let refers = |a: Area, words: bool| {
            let points: String = cells(a).enumerate().filter_map(|(i, (r, c))| Some(format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", match value(r, c) {
                Value::Number(n) => n.to_string(),
                Value::Text(t) if words => escaped(&t.chars().filter(|c| !c.is_control()).collect::<String>()),
                Value::Bool(b) if words => if *b { "TRUE" } else { "FALSE" }.into(),
                Value::Error(e) if words => escaped(e),
                _ => return None,
            }))).collect();
            let (of, had) = if words { ("strRef", "strCache") } else { ("numRef", "numCache") };
            format!("<c:{of}><c:f>{}</c:f><c:{had}><c:ptCount val=\"{}\"/>{points}</c:{had}></c:{of}>", name(a), cells(a).count())
        };
        let round = matches!(kind, Kind::Pie | Kind::Ring);
        let along = d.along.map(|a| refers(a, !cells(a).all(|(r, c)| matches!(value(r, c), Value::Number(_)))));
        let mut series = String::new();
        for (i, (a, named)) in d.series.iter().zip(&d.names).enumerate() {
            let named = named.map(|(r, c)| format!("<c:tx>{}</c:tx>", refers(Area { top: r, left: c, bottom: r, right: c }, true))).unwrap_or_default();
            let look = look(kind, usual(kind, i).as_deref());
            let (x, y) = if kind == Kind::Dots { ("xVal", "yVal") } else { ("cat", "val") };
            let across = along.as_ref().map(|w| format!("<c:{x}>{w}</c:{x}>")).unwrap_or_default();
            series += &format!("<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/>{named}{look}{across}<c:{y}>{}</c:{y}>{}</c:ser>", refers(*a, false), smooth(kind));
        }
        let (one, two) = ("111111111", "222222222");
        let body = group(kind, &series, (one, two));
        let axes = if round { String::new() } else { first_axis(kind, one, two, "") + &second_axis(kind, two, one) };
        // one series is what the chart is called; several are told apart below it
        let title = if d.series.len() == 1 && d.names[0].is_some() { "<c:title><c:overlay val=\"0\"/></c:title><c:autoTitleDeleted val=\"0\"/>" } else { "<c:autoTitleDeleted val=\"1\"/>" };
        let legend = if d.series.len() > 1 || round { LEGEND } else { "" };
        let day = if self.from_1904 { "<c:date1904 val=\"1\"/>" } else { "" };
        format!("{HEAD}<c:chartSpace xmlns:c=\"{DRAWN}chart\" xmlns:a=\"{DRAWN}main\" xmlns:r=\"{OF}\">{day}<c:roundedCorners val=\"0\"/><c:chart>{title}<c:plotArea><c:layout/>{body}{axes}</c:plotArea>{legend}<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart><c:spPr><a:solidFill><a:schemeClr val=\"bg1\"/></a:solidFill>{}</c:spPr></c:chartSpace>", gray(85_000))
    }
}

/// The theme's six colors by name, as Excel does; those after them and a pie's it picks itself
pub(crate) fn usual(kind: Kind, i: usize) -> Option<String> {
    (i < 6 && !matches!(kind, Kind::Pie | Kind::Ring)).then(|| format!("<a:solidFill><a:schemeClr val=\"accent{}\"/></a:solidFill>", i + 1))
}
/// How a series looks, in this color
pub(crate) fn look(kind: Kind, ink: Option<&str>) -> String {
    let look = match (kind, ink) {
        (Kind::Lines, Some(c)) => format!("<c:spPr><a:ln w=\"28575\" cap=\"rnd\">{c}<a:round/></a:ln></c:spPr>"),
        (Kind::Dots, c) => format!("<c:spPr><a:ln w=\"25400\"><a:noFill/></a:ln></c:spPr><c:marker><c:symbol val=\"circle\"/><c:size val=\"5\"/>{}</c:marker>", c.map(|c| format!("<c:spPr>{c}<a:ln w=\"9525\">{c}</a:ln></c:spPr>")).unwrap_or_default()),
        (_, Some(c)) => format!("<c:spPr>{c}</c:spPr>"),
        _ => String::new(),
    };
    look + match kind {
        Kind::Columns | Kind::Bars => "<c:invertIfNegative val=\"0\"/>",
        Kind::Lines => "<c:marker><c:symbol val=\"none\"/></c:marker>",
        _ => "",
    }
}
pub(crate) fn smooth(kind: Kind) -> &'static str {
    if matches!(kind, Kind::Lines | Kind::Dots) { "<c:smooth val=\"0\"/>" } else { "" }
}
/// The series of a kind, over these two axes
pub(crate) fn group(kind: Kind, series: &str, (one, two): (&str, &str)) -> String {
    let ids = format!("<c:axId val=\"{one}\"/><c:axId val=\"{two}\"/>");
    let own = "<c:varyColors val=\"0\"/>";
    let bars = |way: &str| format!("<c:barChart><c:barDir val=\"{way}\"/><c:grouping val=\"clustered\"/>{own}{series}<c:gapWidth val=\"150\"/>{ids}</c:barChart>");
    match kind {
        Kind::Columns => bars("col"),
        Kind::Bars => bars("bar"),
        Kind::Lines => format!("<c:lineChart><c:grouping val=\"standard\"/>{own}{series}<c:marker val=\"1\"/>{ids}</c:lineChart>"),
        Kind::Areas => format!("<c:areaChart><c:grouping val=\"stacked\"/>{own}{series}{ids}</c:areaChart>"),
        Kind::Pie => format!("<c:pieChart><c:varyColors val=\"1\"/>{series}<c:firstSliceAng val=\"0\"/></c:pieChart>"),
        Kind::Ring => format!("<c:doughnutChart><c:varyColors val=\"1\"/>{series}<c:firstSliceAng val=\"0\"/><c:holeSize val=\"50\"/></c:doughnutChart>"),
        Kind::Dots => format!("<c:scatterChart><c:scatterStyle val=\"lineMarker\"/>{own}{series}{ids}</c:scatterChart>"),
    }
}
fn gray(light: u32) -> String {
    format!("<a:ln w=\"9525\"><a:solidFill><a:schemeClr val=\"tx1\"><a:lumMod val=\"{}\"/><a:lumOff val=\"{light}\"/></a:schemeClr></a:solidFill></a:ln>", 100_000 - light)
}
pub(crate) const LEGEND: &str = "<c:legend><c:legendPos val=\"b\"/><c:overlay val=\"0\"/></c:legend>";
/// Where the numbers of an axis cross the other: between two names, or on them
pub(crate) fn crossing(kind: Kind) -> &'static str {
    if matches!(kind, Kind::Areas | Kind::Dots) { "midCat" } else { "between" }
}
struct Axis<'a> { name: &'a str, side: &'a str, lines: bool, line: bool, title: &'a str }
fn axis(a: Axis, id: &str, other: &str, end: &str) -> String {
    let Axis { name, side, title, .. } = a;
    let lines = if a.lines { format!("<c:majorGridlines><c:spPr>{}</c:spPr></c:majorGridlines>", gray(85_000)) } else { String::new() };
    let line = if a.line { gray(75_000) } else { "<a:ln><a:noFill/></a:ln>".into() };
    format!("<c:{name}><c:axId val=\"{id}\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{side}\"/>{lines}{title}<c:numFmt formatCode=\"General\" sourceLinked=\"1\"/><c:majorTickMark val=\"none\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"{}\"/><c:spPr>{line}</c:spPr><c:crossAx val=\"{other}\"/><c:crosses val=\"autoZero\"/>{end}</c:{name}>", if side == "b" || name == "catAx" { "low" } else { "nextTo" })
}
/// The axis the names stand along, or of dots the numbers across
pub(crate) fn first_axis(kind: Kind, id: &str, other: &str, title: &str) -> String {
    let side = if kind == Kind::Bars { "l" } else { "b" };
    match kind {
        Kind::Dots => axis(Axis { name: "valAx", side, lines: true, line: true, title }, id, other, "<c:crossBetween val=\"midCat\"/>"),
        _ => axis(Axis { name: "catAx", side, lines: false, line: true, title }, id, other, "<c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/>"),
    }
}
/// That of the numbers
pub(crate) fn second_axis(kind: Kind, id: &str, other: &str) -> String {
    let side = if kind == Kind::Bars { "b" } else { "l" };
    axis(Axis { name: "valAx", side, lines: true, line: kind == Kind::Dots, title: "" }, id, other, &format!("<c:crossBetween val=\"{}\"/>", crossing(kind)))
}

/// A chart's file over a sheet; what it is called there
fn added(f: &mut Files, sheet: &str, drawing: Option<String>, chart: &str, place: Place, strict: bool) -> Result<String, Refused> {
    let name = f.free("xl/charts/chart", "xml")?;
    f.put(&name, chart.into());
    f.is_a(&name, "drawingml.chart")?;
    let d = match drawing {
        Some(d) => d,
        None => {
            let d = f.free("xl/drawings/drawing", "xml")?;
            f.put(&d, spaces(&format!("{HEAD}<xdr:wsDr xmlns:xdr=\"{DRAWN}spreadsheetDrawing\" xmlns:a=\"{DRAWN}main\"/>"), strict));
            f.is_a(&d, "drawing")?;
            let id = f.related(sheet, "drawing", &d, strict)?;
            let xml = f.text(sheet)?.ok_or(DAMAGED)?;
            f.put(sheet, with_drawing(&xml, "drawing", &id, strict)?);
            d
        }
    };
    let id = f.related(&d, "chart", &name, strict)?;
    let xml = f.text(&d)?.ok_or(DAMAGED)?;
    let (mut t, mut last, mut many) = (Tags::new(&xml), 0u32, 1);
    while let Some(tag) = t.next()? {
        if tag.name == "cNvPr" && tag.open {
            last = last.max(tag.num("id").unwrap_or(0));
            many += u32::from(tag.attr("name").is_some_and(|n| n.starts_with("Chart ")));
        }
    }
    let number = last.checked_add(1).ok_or(DAMAGED)?.max(2);
    let one = format!("<xdr:twoCellAnchor xmlns:xdr=\"{DRAWN}spreadsheetDrawing\" xmlns:a=\"{DRAWN}main\">{}<xdr:graphicFrame macro=\"\"><xdr:nvGraphicFramePr><xdr:cNvPr id=\"{number}\" name=\"Chart {many}\"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></xdr:xfrm><a:graphic><a:graphicData uri=\"{DRAWN}chart\"><c:chart xmlns:c=\"{DRAWN}chart\" xmlns:r=\"{OF}\" r:id=\"{id}\"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor>", place.said("xdr:"));
    let one = spaces(&one, strict);
    f.put(&d, within(&xml, &|_| one.clone())?);
    Ok(id)
}

/// A sheet that says where its drawing is, or its `legacyDrawing`, in the place that has in the order of a sheet
pub(crate) fn with_drawing(xml: &str, what: &str, id: &str, strict: bool) -> Result<String, Refused> {
    let all = Node::read(xml, "sheetData")?;
    let top = all.iter().find(|n| n.tag.name == "worksheet").ok_or(DAMAGED)?;
    let one = format!("<{}{what} xmlns:r=\"{}\" r:id=\"{id}\"/>", top.tag.prefix, spaces(OF, strict));
    // (what stands behind it may be within an element of a newer Excel's)
    let behind = &AFTER[AFTER.iter().position(|n| *n == what).map_or(0, |i| i + 1)..];
    let after = |n: &Node| behind.contains(&n.tag.name) || n.tag.name == "AlternateContent" && n.kids.iter().any(|k| k.kids.iter().any(|k| behind.contains(&k.tag.name)));
    match top.kids.iter().find(|n| after(n)) {
        Some(n) => Ok(format!("{}{one}{}", &xml[..n.tag.from], &xml[n.tag.from..])),
        None => within(xml, &|_| one.clone()),
    }
}

/// An anchor with two other corners. One that said only where it begins, or a
/// place on the sheet, says what it does with cells that move, and stays so
fn put(xml: &str, at: usize, place: Place) -> Result<String, Refused> {
    changed(xml, "", &mut |n| {
        if n.tag.from != at {
            return Ok(Do::default());
        }
        let p = n.tag.prefix;
        let how = match n.tag.name {
            "oneCellAnchor" => Some("oneCell"),
            "absoluteAnchor" => Some("absolute"),
            _ => None,
        };
        let attrs: Vec<(&str, Option<String>)> = how.map(|h| ("editAs", Some(h.to_string()))).into_iter().collect();
        let open = n.tag.with(&attrs, false).replacen(n.tag.name, "twoCellAnchor", 1);
        let rest: String = n.kids.iter().filter(|k| !["from", "to", "ext", "pos"].contains(&k.tag.name)).map(|k| k.whole(xml)).collect();
        Ok(Do { xml: Some(format!("{open}{}{rest}</{p}twoCellAnchor>", place.said(p))), ..Do::default() })
    })?.ok_or(NONE)
}

/// The cell a chart begins in
fn spot(xml: &str, chart: &str) -> Result<(u32, u32), Refused> {
    let (all, mut found, at) = (Node::read(xml, "")?, Vec::new(), anchor_of(xml, chart)?);
    anchors(&all, &mut found);
    let from = found.iter().find(|n| n.tag.from == at).and_then(|n| n.kid("from"));
    let cell = |k: &str| from.and_then(|x| x.kid(k)).and_then(|x| x.words(xml).ok()).and_then(|w| w.trim().parse::<u32>().ok()).unwrap_or(0);
    Ok((cell("row").min(1_048_575), cell("col").min(16_383)))
}

/// A chart taken out, with every file only it used; where it was
fn gone(f: &mut Files, drawing: &str, chart: &str) -> Result<(u32, u32), Refused> {
    let xml = f.p.text(drawing)?;
    let at = anchor_of(&xml, chart)?;
    let was = spot(&xml, chart)?;
    let new = changed(&xml, "", &mut |n| Ok(Do { gone: n.tag.from == at, ..Do::default() }))?.ok_or(NONE)?;
    f.put(drawing, new);
    let of = links(f.p, drawing)?;
    let file = of.get(chart).filter(|(k, _)| k == "chart").ok_or(NONE)?.1.to_lowercase();
    let rels = rels_of(drawing);
    let text = f.p.text(&rels)?;
    f.put(&rels, without(&text, "Relationship", &|t| t.attr("Id").as_deref() == Some(chart))?);
    // (one that something else shows too stays)
    let mut used = 0;
    for name in f.p.names().iter().filter(|n| !n.contains("/_rels/") && !n.starts_with("_rels/")) {
        used += links(f.p, name)?.values().filter(|(_, to)| to.to_lowercase() == file).count();
    }
    if used > 1 {
        return Ok(was);
    }
    let kept = reached(f.p, Some(&file))?;
    let left: Vec<String> = reached(f.p, None)?.into_iter().filter(|n| !kept.contains(n)).collect();
    let types = f.p.text(TYPES)?;
    f.put(TYPES, without(&types, "Override", &|t| t.attr("PartName").is_some_and(|n| left.contains(&n.trim_start_matches('/').to_lowercase())))?);
    for name in left {
        for name in [name.clone(), rels_of(&name)] {
            if f.p.has(&name) {
                f.out.insert(name, None);
            }
        }
    }
    Ok(was)
}
