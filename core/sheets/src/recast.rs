//! A chart that is there with another title, or drawn as another kind. The
//! kind is written anew from the same series: their cells, names, labels and
//! colors stay, and what of the axes both kinds have
use crate::charts::{crossing, first_axis, group, look, second_axis, smooth, spaces, usual, Kind, LEGEND, NONE};
use crate::tree::{changed, Do, Node};
use crate::xml::escaped;
use crate::Refused;

const LONGEST: usize = 255; // letters of a title, as Excel takes when typed
const SEVERAL: Refused = Refused("This chart draws several kinds in one, or has two scales. Open the file in Excel to change its kind.");
const OTHER: Refused = Refused("A chart of this kind can't be changed into another here. Open the file in Excel to do that.");

type Names = Vec<(&'static str, Option<String>)>;

/// A chart's file read: the names our own parts need, and whether it is of the strict kind
fn names(top: &Node) -> Result<(Names, bool), Refused> {
    let own = top.tag.prefix.trim_end_matches(':');
    let strict = top.tag.said(&if own.is_empty() { "xmlns".to_string() } else { format!("xmlns:{own}") }).is_some_and(|n| n.contains("purl.oclc.org"));
    let mut out = Vec::new();
    for (k, end) in [("xmlns:c", "chart"), ("xmlns:a", "main")] {
        match top.tag.said(k) {
            Some(n) if n.ends_with(&format!("/{end}")) => {}
            Some(_) => return Err(NONE),
            None => out.push((k, Some(spaces(&format!("http://schemas.openxmlformats.org/drawingml/2006/{end}"), strict)))),
        }
    }
    Ok((out, strict))
}
fn whole(n: Option<&Node>, xml: &str) -> String {
    n.map(|n| n.whole(xml).to_string()).unwrap_or_default()
}
fn inner(n: &Node, xml: &str) -> String {
    n.kids.iter().map(|k| k.whole(xml)).collect()
}
fn val(n: Option<&Node>) -> Option<String> {
    n.and_then(|n| n.tag.attr("val")).map(Into::into)
}

/// The chart with these words above it, in the look and place of those before;
/// None where nothing changes
pub(crate) fn titled(xml: &str, text: &str) -> Result<Option<String>, Refused> {
    let text: String = text.trim().chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if text.chars().count() > LONGEST {
        return Err(Refused("A title can have 255 characters at most."));
    }
    let nodes = Node::read(xml, "")?;
    let top = nodes.iter().find(|n| n.tag.name == "chartSpace").ok_or(NONE)?;
    let at = top.kid("chart").ok_or(NONE)?;
    let (more, _) = names(top)?;
    let old = at.kid("title");
    let title = if text.is_empty() { String::new() } else {
        // its look is in its words, or beside them where they are a cell's or the series' name
        let look = old.and_then(|t| t.kid("tx").and_then(|x| x.kid("rich")).or_else(|| t.kid("txPr")));
        let first = look.and_then(|l| l.kid("p"));
        let kid = |n: Option<&Node>, k: &str| whole(n.and_then(|n| n.kid(k)), xml);
        let body = Some(kid(look, "bodyPr")).filter(|b| !b.is_empty()).unwrap_or("<a:bodyPr/>".into());
        let part = |k: &str| kid(old, k);
        let overlay = Some(part("overlay")).filter(|o| !o.is_empty()).unwrap_or("<c:overlay val=\"0\"/>".into());
        format!("<c:title><c:tx><c:rich>{body}{}<a:p>{}<a:r>{}<a:t>{}</a:t></a:r></a:p></c:rich></c:tx>{}{overlay}{}</c:title>", kid(look, "lstStyle"), kid(first, "pPr"), kid(first.and_then(|p| p.kid("r")), "rPr"), escaped(&text), part("layout"), part("spPr"))
    };
    let title = format!("{title}<c:autoTitleDeleted val=\"{}\"/>", u8::from(text.is_empty()));
    let (from, chart) = (at.tag.from, at.whole(xml).len());
    let mut rest = String::new();
    for k in at.kids.iter().filter(|k| !["title", "autoTitleDeleted"].contains(&k.tag.name)) {
        rest.push_str(k.whole(xml));
    }
    let new = format!("{}{title}{rest}</{}chart>", at.tag.with(&[], false), at.tag.prefix);
    let out = with(xml, &more, top, &[(from, from + chart, new)]);
    Ok((out != xml).then_some(out))
}

// the file with these parts of it anew, and names its root says too
fn with(xml: &str, more: &Names, top: &Node, parts: &[(usize, usize, String)]) -> String {
    let mut out = String::with_capacity(xml.len() + 2048);
    out.push_str(&xml[..top.tag.from]);
    if more.is_empty() { out.push_str(&xml[top.tag.from..top.tag.to]) } else { out.push_str(&top.tag.with(more, false)) }
    let mut done = top.tag.to;
    for (from, to, new) in parts {
        out.push_str(&xml[done..*from]);
        out.push_str(new);
        done = *to;
    }
    out.push_str(&xml[done..]);
    out
}

/// What a group of series is drawn as, and whether that stands in space
fn kind_of(g: &Node) -> Option<(Kind, bool)> {
    let bars = || if val(g.kid("barDir")).as_deref() == Some("bar") { Kind::Bars } else { Kind::Columns };
    Some(match g.tag.name {
        "barChart" => (bars(), false),
        "bar3DChart" => (bars(), true),
        "lineChart" => (Kind::Lines, false),
        "line3DChart" => (Kind::Lines, true),
        "areaChart" => (Kind::Areas, false),
        "area3DChart" => (Kind::Areas, true),
        "pieChart" => (Kind::Pie, false),
        "pie3DChart" => (Kind::Pie, true),
        "doughnutChart" => (Kind::Ring, false),
        "scatterChart" => (Kind::Dots, false),
        _ => return None,
    })
}
fn is_round(kind: Kind) -> bool {
    matches!(kind, Kind::Pie | Kind::Ring)
}

/// The chart drawn as this kind; None where it is
pub(crate) fn recast(xml: &str, to: Kind) -> Result<Option<String>, Refused> {
    let nodes = Node::read(xml, "")?;
    let top = nodes.iter().find(|n| n.tag.name == "chartSpace").ok_or(NONE)?;
    let at = top.kid("chart").ok_or(NONE)?;
    let plot = at.kid("plotArea").ok_or(NONE)?;
    let (more, strict) = names(top)?;
    let groups: Vec<&Node> = plot.kids.iter().filter(|k| k.tag.name.ends_with("Chart")).collect();
    let axes: Vec<&Node> = plot.kids.iter().filter(|k| ["catAx", "dateAx", "valAx"].contains(&k.tag.name)).collect();
    let [g] = groups[..] else { return Err(if groups.is_empty() { NONE } else { SEVERAL }) };
    let (was, _) = kind_of(g).ok_or(OTHER)?;
    if was == to {
        return Ok(None);
    }
    if axes.len() > 2 {
        return Err(SEVERAL);
    }
    let lying = |k: Kind| k == Kind::Bars;
    let turned = lying(was) != lying(to);
    // the axis of the names, or across, and that of the numbers
    let first = axes.iter().find(|a| a.tag.name != "valAx").or_else(|| axes.iter().find(|a| was == Kind::Dots && matches!(val(a.kid("axPos")).as_deref(), Some("b" | "t")))).copied();
    let second = axes.iter().find(|a| a.tag.name == "valAx" && first.is_none_or(|f| f.tag.from != a.tag.from)).copied();
    let id = |a: Option<&Node>, other: &str| a.and_then(|a| val(a.kid("axId"))).filter(|n| n.bytes().all(|b| b.is_ascii_digit())).unwrap_or(other.into());
    let (one, two) = (id(first, "111111111"), id(second, "222222222"));
    let group = if matches!(was, Kind::Columns | Kind::Bars) && matches!(to, Kind::Columns | Kind::Bars) && g.tag.name == "barChart" {
        changed(g.whole(xml), "", &mut |n| Ok(Do { attrs: if n.tag.name == "barDir" { vec![("val", Some(if lying(to) { "bar" } else { "col" }.into()))] } else { Vec::new() }, ..Do::default() }))?.ok_or(NONE)?
    } else {
        let mut all = String::new();
        for (i, s) in g.kids.iter().filter(|k| k.tag.name == "ser").enumerate() {
            all.push_str(&series(s, xml, i, was, to)?);
        }
        all.push_str(&labels(g.kid("dLbls"), xml, to)?);
        group(to, &all, (&one, &two))
    };
    let axes = if is_round(to) { String::new() } else {
        let new = match first {
            Some(a) if (to == Kind::Dots) == (a.tag.name == "valAx") => axis(a, xml, to, turned)?,
            a => first_axis(to, &one, &two, &whole(a.and_then(|a| a.kid("title")), xml)),
        };
        new + &match second {
            Some(a) => axis(a, xml, to, turned)?,
            None => second_axis(to, &two, &one),
        }
    };
    let keeps = |names: &[&str]| plot.kids.iter().filter(|k| names.contains(&k.tag.name)).map(|k| k.whole(xml)).collect::<String>();
    let area = format!("{}{}{group}{axes}{}{}</{}plotArea>", plot.tag.with(&[], false), keeps(&["layout"]), if is_round(to) { String::new() } else { keeps(&["dTable"]) }, keeps(&["spPr"]), plot.tag.prefix);
    let mut inside = String::new();
    for k in &at.kids {
        match k.tag.name {
            "plotArea" => {
                inside.push_str(&spaces(&area, strict));
                if is_round(to) && at.kid("legend").is_none() {
                    inside.push_str(LEGEND);
                }
            }
            // what stands around one in space
            "view3D" | "floor" | "sideWall" | "backWall" => {}
            // (those left out of it were series, and would be slices now, or the other way)
            "legend" if is_round(was) != is_round(to) => inside.push_str(&changed(k.whole(xml), "", &mut |n| Ok(Do { gone: n.tag.name == "legendEntry", ..Do::default() }))?.unwrap_or_else(|| k.whole(xml).into())),
            _ => inside.push_str(k.whole(xml)),
        }
    }
    let (from, len) = (at.tag.from, at.whole(xml).len());
    let new = format!("{}{inside}</{}chart>", at.tag.with(&[], false), at.tag.prefix);
    Ok(Some(with(xml, &more, top, &[(from, from + len, new)])))
}

// a series drawn otherwise: the same cells, name, labels and color
fn series(s: &Node, xml: &str, i: usize, was: Kind, to: Kind) -> Result<String, Refused> {
    let fill = |n: Option<&Node>| whole(n.and_then(|n| n.kid("solidFill")), xml);
    let shape = s.kid("spPr");
    let line = shape.and_then(|p| p.kid("ln"));
    let ink = match was {
        Kind::Lines => fill(line),
        Kind::Dots => Some(fill(s.kid("marker").and_then(|m| m.kid("spPr")))).filter(|f| !f.is_empty()).unwrap_or_else(|| fill(line)),
        Kind::Pie | Kind::Ring => String::new(),
        _ => fill(shape),
    };
    let n = val(s.kid("idx")).and_then(|n| n.parse().ok()).unwrap_or(i);
    let ink = if is_round(to) { None } else { Some(ink).filter(|f| !f.is_empty()).or_else(|| usual(to, n)) };
    let part = |k: &str| whole(s.kid(k), xml);
    let cells = |old: [&str; 2], new: &str| old.iter().find_map(|k| s.kid(k)).map(|n| format!("<c:{new}>{}</c:{new}>", inner(n, xml))).unwrap_or_default();
    let (x, y) = if to == Kind::Dots { ("xVal", "yVal") } else { ("cat", "val") };
    Ok(format!("<c:ser>{}{}{}{}{}{}{}{}</c:ser>", part("idx"), part("order"), part("tx"), look(to, ink.as_deref()), labels(s.kid("dLbls"), xml, to)?, cells(["cat", "xVal"], x), cells(["val", "yVal"], y), smooth(to)))
}

// labels beside what they name: where exactly is another matter for each kind,
// and Excel calls a file broken that says a place its kind hasn't
fn labels(n: Option<&Node>, xml: &str, to: Kind) -> Result<String, Refused> {
    let Some(n) = n else { return Ok(String::new()) };
    let gone: &[&str] = if is_round(to) { &["dLblPos"] } else { &["dLblPos", "showLeaderLines", "leaderLines", "extLst"] };
    Ok(changed(n.whole(xml), "", &mut |k| Ok(Do { gone: gone.contains(&k.tag.name), ..Do::default() }))?.unwrap_or_else(|| n.whole(xml).into()))
}

// an axis that stays, on the side its kind wants it
fn axis(a: &Node, xml: &str, to: Kind, turned: bool) -> Result<String, Refused> {
    let own = a.whole(xml);
    let end = Node::read(own, "")?.first().and_then(|a| a.kid("title")).map_or(0..0, |t| t.tag.from..t.tag.from + t.whole(own).len());
    Ok(changed(own, "", &mut |n| {
        let mut out = Do::default();
        match n.tag.name {
            "axPos" if turned => {
                let side = match n.tag.attr("val").as_deref() {
                    Some("b") => "l",
                    Some("t") => "r",
                    Some("r") => "t",
                    _ => "b",
                };
                out.attrs.push(("val", Some(side.into())));
            }
            "crossBetween" => out.attrs.push(("val", Some(crossing(to).into()))),
            // its title turns with it
            "layout" if turned && end.contains(&n.tag.from) => out.gone = true,
            "bodyPr" if turned && end.contains(&n.tag.from) => {
                out.attrs.extend([("rot", None), ("vert", None)]);
            }
            _ => {}
        }
        Ok(out)
    })?.unwrap_or_else(|| own.into()))
}
