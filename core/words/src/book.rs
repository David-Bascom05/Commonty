//! Excel's and OpenDocument's sheets: a row to a line, its cells apart by
//! tabs. Dates are written year first and numbers without the commas between
//! thousands; hidden sheets are left out, as the viewer leaves them
use crate::zip::{attr, links, Piece, Zip};
use crate::Out;
use std::collections::HashSet;

/// the text all cells share, of which each says a number
const SHARED: usize = 256 << 20;
const ROWS: u32 = 1_048_576;

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Plain,
    Percent,
    Date,
}

// what a number's format makes of it: [colours] and "words" say nothing
fn shape(code: &str) -> Shape {
    let (mut quoted, mut inside, mut skip) = (false, false, false);
    for c in code.split(';').next().unwrap_or_default().chars() {
        if std::mem::take(&mut skip) {
            continue;
        }
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '\\' | '_' | '*' => skip = true,
            '[' => inside = true,
            ']' => inside = false,
            _ if inside => {}
            '%' => return Shape::Percent,
            'y' | 'Y' | 'd' | 'D' | 'm' | 'M' | 'h' | 'H' | 's' | 'S' => return Shape::Date,
            _ => {}
        }
    }
    Shape::Plain
}

fn built_in(id: u32) -> Shape {
    match id {
        9 | 10 => Shape::Percent,
        14..=22 | 45..=47 => Shape::Date,
        _ => Shape::Plain,
    }
}

// 15 digits, as Excel keeps them: 0.1 + 0.2 is 0.3
fn number(n: f64) -> String {
    format!("{:.14e}", n).parse::<f64>().unwrap_or(n).to_string()
}

pub(crate) fn date(n: f64, from_1904: bool) -> Option<String> {
    let secs = ((n + if from_1904 { 1462.0 } else { 0.0 }) * 86_400.0).round();
    if !(0.0..2_958_466.0 * 86_400.0).contains(&secs) {
        return None;
    }
    let (day, sec) = ((secs / 86_400.0).floor() as i64, (secs % 86_400.0) as i64);
    let time = format!("{:02}:{:02}", sec / 3600, sec / 60 % 60);
    if day == 0 {
        return Some(time);
    }
    // Excel counts a 29 February 1900 there never was
    let days = if day < 60 { day + 1 } else { day } - 25_569 + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let ymd = format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + i64::from(m <= 2));
    Some(if sec == 0 { ymd } else { format!("{ymd} {time}") })
}

fn shapes(zip: &mut Zip) -> Vec<Shape> {
    let (mut own, mut of, mut inside) = (std::collections::HashMap::new(), Vec::new(), false);
    let _ = zip.xml("xl/styles.xml", &mut |p| {
        match p {
            Piece::Open("numFmt", t) => {
                if let (Some(id), Some(code)) = (attr(t, "numFmtId").and_then(|n| n.parse::<u32>().ok()), attr(t, "formatCode")) {
                    own.insert(id, shape(&code));
                }
            }
            Piece::Open("cellXfs", _) => inside = true,
            Piece::Close("cellXfs") => inside = false,
            Piece::Open("xf", t) if inside => {
                let id = attr(t, "numFmtId").and_then(|n| n.parse().ok()).unwrap_or(0);
                of.push(own.get(&id).copied().unwrap_or_else(|| built_in(id)));
            }
            _ => {}
        }
        of.len() < 100_000
    });
    of
}

// the text cells share, end to end, and where each ends
fn shared(zip: &mut Zip, file: &str) -> Option<(String, Vec<usize>)> {
    let (mut all, mut ends) = (String::new(), Vec::new());
    let (mut text, mut sound) = (false, 0);
    zip.xml(file, &mut |p| {
        match p {
            // how a word is read aloud, in Japanese: not shown
            Piece::Open("rPh", _) => sound += 1,
            Piece::Close("rPh") => sound -= 1,
            Piece::Open("t", _) => text = sound == 0,
            Piece::Close("t") => text = false,
            Piece::Text(s) if text => all.push_str(s),
            Piece::Close("si") => ends.push(all.len()),
            _ => {}
        }
        all.len() < SHARED
    })?;
    (all.len() < SHARED).then_some((all, ends))
}

pub(crate) fn excel(b: &[u8], out: &mut Out) -> Option<()> {
    let mut zip = Zip::open(b)?;
    let links = links(&mut zip, "xl/workbook.xml");
    let (mut sheets, mut from_1904) = (Vec::new(), false);
    zip.xml("xl/workbook.xml", &mut |p| {
        match p {
            Piece::Open("workbookPr", t) => from_1904 = matches!(attr(t, "date1904").as_deref(), Some("1" | "true")),
            Piece::Open("sheet", t) if attr(t, "state").is_none_or(|s| s == "visible") => {
                if let (Some(name), Some(file)) = (attr(t, "name"), attr(t, "id").and_then(|id| links.get(&id))) {
                    sheets.push((name, file.clone()));
                }
            }
            _ => {}
        }
        sheets.len() < 1_000
    })?;
    let shapes = shapes(&mut zip);
    let (words, ends) = if zip.has("xl/sharedStrings.xml") { shared(&mut zip, "xl/sharedStrings.xml")? } else { Default::default() };
    let say = |kind: &str, style: usize, v: &str| -> Option<String> {
        Some(match kind {
            "s" => {
                let n: usize = v.trim().parse().ok()?;
                words.get(if n == 0 { 0 } else { *ends.get(n - 1)? }..*ends.get(n)?)?.to_string()
            }
            "b" => if v.trim() == "1" { "TRUE" } else { "FALSE" }.into(),
            "n" => {
                let n: f64 = v.trim().parse().ok().filter(|n: &f64| n.is_finite())?;
                match shapes.get(style).copied().unwrap_or(Shape::Plain) {
                    Shape::Plain => number(n),
                    Shape::Percent => number(n * 100.0) + "%",
                    Shape::Date => date(n, from_1904).unwrap_or_else(|| number(n)),
                }
            }
            // a formula's text, a cell's own, an error: as it is
            _ => v.to_string(),
        })
    };
    let mut all = Some(());
    for (name, file) in sheets {
        if !out.more() {
            return None;
        }
        out.part('s', &name);
        let (mut row, mut line) = (0u32, String::new());
        let (mut kind, mut style, mut value, mut text) = (String::new(), 0, String::new(), false);
        let read = zip.xml(&file, &mut |p| {
            match p {
                Piece::Open("row", t) => {
                    row = attr(t, "r").and_then(|n| n.parse().ok()).unwrap_or(row + 1);
                    line.clear();
                }
                Piece::Open("c", t) => {
                    kind = attr(t, "t").unwrap_or_else(|| "n".into());
                    style = attr(t, "s").and_then(|n| n.parse().ok()).unwrap_or(0);
                    value.clear();
                }
                Piece::Open("v" | "t", _) => text = true,
                Piece::Close("v" | "t") => text = false,
                Piece::Text(s) if text => value.push_str(s),
                Piece::Close("c") => {
                    if let Some(s) = say(&kind, style, &value).filter(|s| !s.is_empty()) {
                        if !line.is_empty() {
                            line.push('\t');
                        }
                        line.push_str(&s);
                    }
                }
                Piece::Close("row") => {
                    if !line.is_empty() {
                        out.row(row, &line);
                    }
                    return row <= ROWS && out.more();
                }
                _ => {}
            }
            // a cell or a row past all bounds ends the sheet
            value.len() < 1 << 20 && line.len() < 16 << 20
        });
        // one sheet that does not read leaves the others
        if read.is_none() {
            all = None;
        }
    }
    all
}

pub(crate) fn open(b: &[u8], out: &mut Out) -> Option<()> {
    let mut zip = Zip::open(b)?;
    // styles of tables not shown
    let (mut hidden, mut style) = (HashSet::new(), String::new());
    zip.xml("content.xml", &mut |p| {
        match p {
            Piece::Open("style", t) => style = attr(t, "name").unwrap_or_default(),
            Piece::Open("table-properties", t) if attr(t, "display").as_deref() == Some("false") => drop(hidden.insert(style.clone())),
            Piece::Open("body", _) => return false,
            _ => {}
        }
        true
    })?;
    let (mut on, mut skip, mut row, mut times, mut lines) = (false, 0, 0u32, 1u32, 0);
    let (mut line, mut value) = (String::new(), String::new());
    zip.xml("content.xml", &mut |p| {
        match p {
            Piece::Open("annotation" | "tracked-changes" | "shapes", _) => skip += 1,
            Piece::Close("annotation" | "tracked-changes" | "shapes") => skip -= 1,
            _ if skip > 0 => {}
            Piece::Open("table", t) => {
                on = !attr(t, "style-name").is_some_and(|s| hidden.contains(&s));
                row = 0;
                if on {
                    out.part('s', &attr(t, "name").unwrap_or_default());
                }
            }
            Piece::Close("table") => on = false,
            _ if !on => {}
            Piece::Open("table-row", t) => {
                times = attr(t, "number-rows-repeated").and_then(|n| n.parse().ok()).unwrap_or(1).clamp(1, ROWS);
                row = row.saturating_add(1);
                line.clear();
            }
            Piece::Open("table-cell", _) => value.clear(),
            Piece::Open("p", _) => {
                lines += 1;
                if !value.is_empty() {
                    value.push(' ');
                }
            }
            Piece::Close("p") => lines -= 1,
            Piece::Text(s) if lines > 0 => value.push_str(s),
            Piece::Open("s", t) if lines > 0 => value.push_str(&" ".repeat(attr(t, "c").and_then(|n| n.parse().ok()).unwrap_or(1).min(80))),
            Piece::Close("table-cell") if !value.is_empty() => {
                if !line.is_empty() {
                    line.push('\t');
                }
                line.push_str(&value);
                value.clear();
            }
            // rows alike are said once, at the first of them
            Piece::Close("table-row") => {
                if !line.is_empty() {
                    out.row(row, &line);
                }
                row = row.saturating_add(times - 1);
            }
            _ => {}
        }
        value.len() < 1 << 20 && line.len() < 16 << 20 && out.more()
    })
}
