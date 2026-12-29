//! How wide columns are and how high rows, and which are not shown at all.
//! Only that is written: every cell stays as it is
use crate::book::{Book, Changed};
use crate::filter::{rows, Attrs};
use crate::formula::{Area, COLUMNS, ROWS};
use crate::shift::HELD;
use crate::styles::{Borders, Look, Numbers};
use crate::tree::Node;
use crate::xml::Tag;
use crate::{Refused, DAMAGED};
use std::collections::{BTreeMap, BTreeSet};

/// px of a digit in Excel's own letters, in which it counts a width
const DIGIT: f64 = 7.0;
const WIDEST: f64 = 255.0 * DIGIT;
const HIGHEST: f64 = 546.0;
const MOST: u32 = 100_000; // rows at once
const LOST: Refused = Refused("This can't be changed safely here. Nothing was changed.");

/// Columns, or rows, each from and to, and their px at Excel's full size: None
/// where a row is as high as what is in it, or only `hidden` changes
#[derive(Clone, Debug, PartialEq)]
pub struct Size {
    pub sheet: usize,
    pub columns: bool,
    pub sizes: Vec<(u32, u32, Option<f64>)>,
    pub hidden: Option<bool>,
}

fn short(n: f64) -> String {
    format!("{:.4}", n).trim_end_matches('0').trim_end_matches('.').to_string()
}

impl Book {
    pub fn size(&mut self, by: &Size, now: f64) -> Result<Changed, Refused> {
        let s = self.sheets.get(by.sheet).ok_or(DAMAGED)?;
        let file = s.file.clone().ok_or(DAMAGED)?;
        if s.locked {
            return Err(Refused("The sheet is protected in Excel, so its rows and columns can't be changed here."));
        }
        let end = if by.columns { COLUMNS } else { ROWS };
        let fits = by.sizes.windows(2).all(|w| w[0].1 < w[1].0) && by.sizes.iter().all(|(a, b, px)| a <= b && *b < end && px.is_none_or(|x| x.is_finite() && x >= 0.0));
        let nothing = by.columns && by.hidden.is_none() && by.sizes.iter().any(|x| x.2.is_none());
        let (Some(first), Some(last), false, true) = (by.sizes.first(), by.sizes.last(), nothing, fits) else { return Err(DAMAGED) };
        if !by.columns && last.1 - first.0 >= MOST {
            return Err(Refused("That is more rows than can be changed at once."));
        }
        // rows a filter hides stay so, whatever is chosen around them
        let filters: Vec<_> = s.filter.iter().chain(self.tables.iter().filter(|t| t.sheet == by.sheet).filter_map(|t| t.filter.as_ref())).filter(|f| f.1).map(|f| f.0).collect();
        let sifted: BTreeSet<u32> = s.hidden.iter().copied().filter(|r| filters.iter().any(|a| a.top < *r && *r <= a.bottom)).collect();
        let among = |r: &u32| by.sizes.iter().any(|x| x.0 <= *r && *r <= x.1);
        if !by.columns && by.hidden == Some(false) && sifted.iter().any(among) && !s.hidden.iter().any(|r| among(r) && !sifted.contains(r)) {
            return Err(Refused("A filter hides these rows. To see them, choose Filter, then Show all rows."));
        }
        let mid = Book::open(self.bytes()?).map_err(|_| LOST)?;
        let xml = mid.package.text(&file)?;
        let new = if by.columns { columns(&xml, by)? } else {
            let of = |r: u32| by.sizes.iter().find(|(a, b, _)| *a <= r && r <= *b).map(|x| x.2);
            rows(&xml, (first.0, last.1), &|r, tag| match (of(r).filter(|_| !sifted.contains(&r)), by.hidden) {
                (None, _) => Vec::new(),
                (Some(_), Some(hide)) => hidden(tag, hide),
                (Some(px), None) => {
                    let mut out: Attrs = vec![("ht", px.map(|x| short(x.min(HIGHEST) * 0.75))), ("customHeight", px.map(|_| "1".into()))];
                    out.extend(hidden(tag, false));
                    out
                }
            })?
        };
        let mut new = Book::open(mid.package.with(&BTreeMap::from([(file, Some(new))]))?).map_err(|_| LOST)?;
        if !mid.has_the_cells_of(&new) {
            return Err(LOST);
        }
        let at = if by.columns { (by.sheet, 0, first.0) } else { (by.sheet, first.0, 0) };
        let dirty = if by.columns { Default::default() } else { mid.counting() };
        self.carry(&mut new, dirty, &Some, now)?;
        self.became(new, at);
        while self.held_cells() > HELD && self.forget() {}
        Ok(self.whole(Some(at)))
    }
}

impl Book {
    // cells with letters of another size, and rows whose height Excel had seen
    // to again without one: every program makes them as high as they need. A
    // height a person gave stays
    pub(crate) fn grown(&mut self, sheet: usize, a: Area, look: Look, numbers: Option<Numbers>, borders: Option<Borders>, now: f64) -> Result<Changed, Refused> {
        let file = self.sheets.get(sheet).and_then(|s| s.file.clone()).ok_or(DAMAGED)?;
        let mut mid = Book::open(self.bytes()?).map_err(|_| LOST)?;
        if mid.dressed(sheet, a, look, numbers, borders)?.cells.is_empty() {
            return Ok(self.told(&[]));
        }
        let drawn = Book::open(mid.bytes()?).map_err(|_| LOST)?;
        let new = rows(&drawn.package.text(&file)?, (a.top, a.bottom), &|_, tag| match tag {
            Some(t) if t.attr("ht").is_some() && t.on("customHeight") != Some(true) => vec![("ht", None)],
            _ => Vec::new(),
        })?;
        let mut new = Book::open(drawn.package.with(&BTreeMap::from([(file, Some(new))]))?).map_err(|_| LOST)?;
        if !mid.has_the_cells_of(&new) || !mid.styles.same(&new.styles) {
            return Err(LOST);
        }
        let at = (sheet, a.top, a.left);
        self.carry(&mut new, Default::default(), &Some, now)?;
        self.became(new, at);
        while self.held_cells() > HELD && self.forget() {}
        Ok(self.whole(Some(at)))
    }
}

fn hidden(tag: Option<&Tag>, hide: bool) -> Attrs {
    if hide || tag.is_some_and(|t| t.on("hidden") == Some(true)) { vec![("hidden", hide.then(|| "1".into()))] } else { Vec::new() }
}

// the sheet with its list of columns anew: those that are parted keep what they say
fn columns(xml: &str, by: &Size) -> Result<String, Refused> {
    let nodes = Node::read(xml, "sheetData")?;
    let all = nodes.iter().find(|n| n.tag.name == "worksheet").ok_or(DAMAGED)?;
    let p = all.tag.prefix;
    let old = all.kid("cols");
    let mut had: Vec<(u32, u32, Option<&Tag>)> = Vec::new();
    for c in old.map_or(&[][..], |o| &o.kids[..]).iter().filter(|c| c.tag.name == "col") {
        let (Some(a), Some(b)) = (c.tag.num("min").and_then(|n| n.checked_sub(1)), c.tag.num("max").and_then(|n| n.checked_sub(1))) else { return Err(DAMAGED) };
        if a > b || had.last().is_some_and(|l| l.1 >= a) {
            return Err(DAMAGED);
        }
        had.push((a, b.min(COLUMNS - 1), Some(&c.tag)));
    }
    // each stretch of columns that are alike: where one of either begins or ends
    let mut cuts: Vec<u32> = had.iter().map(|x| (x.0, x.1)).chain(by.sizes.iter().map(|x| (x.0, x.1))).flat_map(|(a, b)| [a, b + 1]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut out = String::new();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1] - 1);
        let was = had.iter().find(|x| x.0 <= a && b <= x.1).and_then(|x| x.2);
        let to = by.sizes.iter().find(|x| x.0 <= a && b <= x.1);
        let mut attrs: Attrs = vec![("min", Some((a + 1).to_string())), ("max", Some((b + 1).to_string()))];
        match (to, by.hidden) {
            (Some(_), Some(hide)) => {
                attrs.extend(hidden(was, hide));
                // Excel wants a width of every column it lists
                if hide && was.is_none_or(|t| t.attr("width").is_none()) {
                    attrs.push(("width", Some("9.140625".into())));
                }
            }
            (Some((_, _, Some(px))), None) => {
                attrs.extend([("width", Some(short(px.min(WIDEST) / DIGIT))), ("customWidth", Some("1".into())), ("bestFit", None)]);
                attrs.extend(hidden(was, false));
            }
            _ => {}
        }
        match was {
            Some(t) => out.push_str(&t.with(&attrs, true)),
            // shown that never was hidden
            None if to.is_none() || attrs.len() == 2 => {}
            None => out.push_str(&format!("<{p}col{}/>", attrs.iter().filter_map(|(k, v)| v.as_ref().map(|v| format!(" {k}=\"{v}\""))).collect::<String>())),
        }
    }
    let new = if out.is_empty() { out } else { format!("<{p}cols>{out}</{p}cols>") };
    let (from, to) = match old {
        Some(o) => (o.tag.from, o.tag.from + o.whole(xml).len()),
        None => all.kid("sheetData").map(|d| (d.tag.from, d.tag.from)).ok_or(DAMAGED)?,
    };
    Ok([&xml[..from], &new, &xml[to..]].concat())
}
