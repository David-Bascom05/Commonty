//! How cells look: what a number is written as, whether a cell is locked, and
//! the looks a person gives. A day typed into a plain cell gives it the look of
//! a day, as Excel does. Every new look is a style of the file and what is
//! changed in it, one more at the end of the file's: none there is touched
use crate::formula::Area;
use crate::xml::{Tag, Tags};
use crate::{Refused, DAMAGED};
use std::collections::{BTreeMap, HashMap};

const MOST: usize = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    General,
    Text,
    Percent,
    Date,
    Time,
    Both,
    Other,
}

#[derive(Clone, Copy)]
pub(crate) struct Style {
    pub(crate) shape: Shape,
    pub(crate) locked: bool,
    /// whether there is a line on its left, right, top and bottom
    pub(crate) edges: [bool; 4],
    /// of its letters, in half points
    pub(crate) size: u16,
}
const USUAL: u16 = 22;
pub(crate) const SIDES: [&str; 4] = ["left", "right", "top", "bottom"];

/// Red, green and blue
pub type Colour = [u8; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Across {
    Left,
    Center,
    Right,
}
impl Across {
    pub fn name(self) -> &'static str {
        match self {
            Across::Left => "left",
            Across::Center => "center",
            Across::Right => "right",
        }
    }
}

/// A line round a cell, black
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Line {
    Thin,
    Medium,
}

/// Which lines the cells chosen get, as a person picks it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Borders {
    None,
    All,
    Outside,
    Thick,
    Left,
    Right,
    Top,
    Bottom,
}
/// What becomes of each side, in the order of `SIDES`
pub type Edges = [Option<Option<Line>>; 4];
impl Borders {
    /// The sides of the cell at `r`, `c` of `a`
    pub(crate) fn of(self, a: Area, r: u32, c: u32) -> Edges {
        let outer = [c == a.left, c == a.right, r == a.top, r == a.bottom];
        let only = |i: usize| std::array::from_fn(|k| (k == i && outer[i]).then_some(Some(Line::Thin)));
        match self {
            Borders::None => [Some(None); 4],
            Borders::All => [Some(Some(Line::Thin)); 4],
            Borders::Outside => outer.map(|on| on.then_some(Some(Line::Thin))),
            Borders::Thick => outer.map(|on| on.then_some(Some(Line::Medium))),
            Borders::Left => only(0),
            Borders::Right => only(1),
            Borders::Top => only(2),
            Borders::Bottom => only(3),
        }
    }
    /// The cells around `a` whose line on the same edge goes, each with its
    /// side: the edge is one, and what was picked last holds
    pub(crate) fn beside(self, a: Area) -> Vec<(u32, u32, usize)> {
        let on = |i: usize| match self {
            Borders::Left => i == 0,
            Borders::Right => i == 1,
            Borders::Top => i == 2,
            Borders::Bottom => i == 3,
            _ => true,
        };
        let mut out = Vec::new();
        if on(0) && a.left > 0 { out.extend((a.top..=a.bottom).map(|r| (r, a.left - 1, 1))); }
        if on(1) { out.extend((a.top..=a.bottom).map(|r| (r, a.right + 1, 0))); }
        if on(2) && a.top > 0 { out.extend((a.left..=a.right).map(|c| (a.top - 1, c, 3))); }
        if on(3) { out.extend((a.left..=a.right).map(|c| (a.bottom + 1, c, 2))); }
        out
    }
}

/// What of a cell's look is changed; None stays as it is. A colour or a side
/// that is `Some(None)` is taken off
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub under: Option<bool>,
    pub colour: Option<Option<Colour>>,
    pub ground: Option<Option<Colour>>,
    pub across: Option<Option<Across>>,
    /// the number of a format, of the file's own or one every Excel knows
    pub format: Option<u32>,
    /// of its letters, in half points
    pub size: Option<u16>,
    pub edges: Edges,
}

/// What numbers are written as, as a person picks it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Numbers {
    General,
    Number,
    Percent,
    Dollars,
    Euros,
    Pounds,
    Date,
    Time,
    Text,
    /// a digit more after the point, or one less, than a cell has
    More,
    Fewer,
}

impl Look {
    fn over(self, was: Look) -> Look {
        Look { bold: self.bold.or(was.bold), italic: self.italic.or(was.italic), under: self.under.or(was.under), colour: self.colour.or(was.colour), ground: self.ground.or(was.ground), across: self.across.or(was.across), format: self.format.or(was.format), size: self.size.or(was.size), edges: std::array::from_fn(|i| self.edges[i].or(was.edges[i])) }
    }
}

/// A style that is not in the file yet: like one of the file, but for `look`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub style: u32,
    pub like: u32,
    pub look: Look,
    /// its format's code, where its number says nothing outside this file
    pub code: Option<String>,
}

pub(crate) struct Styles {
    pub(crate) all: Vec<Style>,
    /// those of the file; the rest are `added`: like which one of them, and what differs
    of_file: usize,
    added: Vec<(u32, Look)>,
    ids: Vec<u32>,
    /// the file's own formats by their numbers, and those made since
    codes: BTreeMap<u32, String>,
    new_codes: Vec<u32>,
    there: bool,
}

pub(crate) fn shape(code: &str) -> Shape {
    let (mut quoted, mut inside, mut skip, mut day, mut time) = (false, false, false, false, false);
    let first = code.split(';').next().unwrap_or_default();
    if first.trim() == "@" {
        return Shape::Text;
    }
    if first.eq_ignore_ascii_case("general") {
        return Shape::General;
    }
    for c in first.chars() {
        if std::mem::take(&mut skip) {
            continue;
        }
        match c.to_ascii_lowercase() {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '\\' | '_' | '*' => skip = true,
            '[' => inside = true,
            ']' => inside = false,
            'h' | 's' => time = true,
            _ if inside => {}
            '%' => return Shape::Percent,
            'y' | 'd' => day = true,
            _ => {}
        }
    }
    // months alone, "mmm", are days too; m beside an hour is minutes
    match (day || (!time && first.contains(['m', 'M'])), time) {
        (true, true) => Shape::Both,
        (true, false) => Shape::Date,
        (false, true) => Shape::Time,
        _ => Shape::Other,
    }
}

fn built_in(id: u32) -> Shape {
    match id {
        0 => Shape::General,
        9 | 10 => Shape::Percent,
        14..=17 => Shape::Date,
        18..=21 | 45..=47 => Shape::Time,
        22 => Shape::Both,
        49 => Shape::Text,
        _ => Shape::Other,
    }
}

/// The code of a format every Excel knows, where digits after the point can be
/// counted in it
fn code_of(id: u32) -> Option<&'static str> {
    Some(match id {
        0 => "General",
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        5 => r##""$"#,##0_);\("$"#,##0\)"##,
        6 => r##""$"#,##0_);[Red]\("$"#,##0\)"##,
        7 => r##""$"#,##0.00_);\("$"#,##0.00\)"##,
        8 => r##""$"#,##0.00_);[Red]\("$"#,##0.00\)"##,
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        37 => r"#,##0_);\(#,##0\)",
        38 => r"#,##0_);[Red]\(#,##0\)",
        39 => r"#,##0.00_);\(#,##0.00\)",
        40 => r"#,##0.00_);[Red]\(#,##0.00\)",
        41 => r##"_(* #,##0_);_(* \(#,##0\);_(* "-"_);_(@_)"##,
        42 => r##"_("$"* #,##0_);_("$"* \(#,##0\);_("$"* "-"_);_(@_)"##,
        43 => r##"_(* #,##0.00_);_(* \(#,##0.00\);_(* "-"??_);_(@_)"##,
        44 => r##"_("$"* #,##0.00_);_("$"* \(#,##0.00\);_("$"* "-"??_);_(@_)"##,
        _ => return None,
    })
}

/// A format with one digit more after its point, or one less. None where it
/// counts none (days, words, fractions), or has as few or as many as can be.
/// `shown`: how many there are to see where the format leaves it to the number
pub(crate) fn decimals(code: &str, more: bool, shown: usize) -> Option<String> {
    match shape(code) {
        Shape::General => {
            let n = if more { (shown + 1).min(15) } else { shown.saturating_sub(1) };
            return Some(if n == 0 { "0".into() } else { format!("0.{}", "0".repeat(n)) });
        }
        Shape::Other | Shape::Percent => {}
        _ => return None,
    }
    let b: Vec<char> = code.chars().collect();
    let (mut out, mut i, mut changed) = (String::with_capacity(code.len() + 4), 0, false);
    while i < b.len() {
        // one part, to its ";": where its last digit stands, its point, and how many follow that
        let (from, mut last, mut point, mut after, mut real, mut quoted, mut inside, mut power) = (i, None, None, 0, false, false, false, false);
        while i < b.len() {
            match b[i] {
                '"' if !inside => quoted = !quoted,
                _ if quoted => {}
                '[' => inside = true,
                ']' => inside = false,
                _ if inside => {}
                '\\' | '_' | '*' => i += 1,
                ';' => break,
                '/' => return None,
                'E' | 'e' => power = true,
                '.' if !power && point.is_none() => point = Some(i),
                '0' | '#' | '?' if !power => {
                    last = Some(i);
                    real = real || b[i] != '?';
                    after += usize::from(point.is_some());
                }
                _ => {}
            }
            i += 1;
        }
        let to = i.min(b.len());
        let part = |a: usize, z: usize| b[a..z].iter().collect::<String>();
        match (last.filter(|_| real), point) {
            (Some(l), None) if more => out.push_str(&format!("{}.0{}", part(from, l + 1), part(l + 1, to))),
            (Some(l), Some(_)) if more && after < 15 => out.push_str(&format!("{}0{}", part(from, l + 1), part(l + 1, to))),
            (Some(l), Some(p)) if !more && after > 0 && l > p => out.push_str(&format!("{}{}", part(from, if after == 1 { p } else { l }), part(l + 1, to))),
            _ => {
                out.push_str(&part(from, to));
                if i < b.len() {
                    out.push(';');
                }
                i += 1;
                continue;
            }
        }
        changed = true;
        if i < b.len() {
            out.push(';');
        }
        i += 1;
    }
    changed.then_some(out)
}

impl Styles {
    /// The number of a style's format
    pub(crate) fn format(&self, n: u32) -> u32 {
        self.ids.get(n as usize).copied().unwrap_or(0)
    }
    /// Whether a format of this number, used in the file, writes days
    pub(crate) fn is_day(&self, id: u32) -> bool {
        matches!(self.shape_of(id), Shape::Date | Shape::Both)
    }
    fn shape_of(&self, id: u32) -> Shape {
        self.codes.get(&id).map_or_else(|| built_in(id), |c| shape(c))
    }
    pub(crate) fn read(xml: Option<&str>) -> Result<Styles, Refused> {
        let plain = Style { shape: Shape::General, locked: true, edges: [false; 4], size: USUAL };
        let (mut codes, mut own, mut all, mut ids, mut inside) = (BTreeMap::new(), HashMap::new(), Vec::new(), Vec::new(), false);
        let (mut fonts, mut borders, mut list): (Vec<u16>, Vec<[bool; 4]>, _) = (Vec::new(), Vec::new(), "");
        let mut t = Tags::new(xml.unwrap_or_default());
        while let Some(tag) = t.next()? {
            match tag.name {
                "numFmt" if tag.open => {
                    if let (Some(id), Some(code)) = (tag.num("numFmtId"), tag.attr("formatCode")) {
                        own.insert(id, shape(&code));
                        codes.insert(id, code.into_owned());
                    }
                }
                "cellXfs" => inside = tag.open && !tag.close,
                "fonts" | "borders" => list = if tag.open && !tag.close { tag.name } else { "" },
                "font" if list == "fonts" && tag.open => fonts.push(USUAL),
                "sz" if list == "fonts" && tag.open => {
                    if let (Some(f), Some(n)) = (fonts.last_mut(), tag.attr("val").and_then(|v| v.trim().parse::<f64>().ok())) {
                        *f = (n * 2.0).round().clamp(0.0, 2000.0) as u16;
                    }
                }
                "border" if list == "borders" && tag.open => borders.push([false; 4]),
                "left" | "right" | "top" | "bottom" if list == "borders" && tag.open => {
                    if let Some(b) = borders.last_mut().filter(|_| tag.attr("style").is_some_and(|s| s != "none")) {
                        b[SIDES.iter().position(|s| *s == tag.name).unwrap_or(0)] = true;
                    }
                }
                "xf" if inside && tag.open => {
                    let id = tag.num("numFmtId").unwrap_or(0);
                    ids.push(id);
                    all.push(Style { shape: own.get(&id).copied().unwrap_or_else(|| built_in(id)), locked: true,
                        edges: borders.get(tag.num("borderId").unwrap_or(0) as usize).copied().unwrap_or_default(), size: fonts.get(tag.num("fontId").unwrap_or(0) as usize).copied().unwrap_or(USUAL) });
                }
                "protection" if inside && tag.open && tag.on("locked") == Some(false) => {
                    if let Some(s) = all.last_mut() {
                        s.locked = false;
                    }
                }
                _ => {}
            }
            if all.len() > MOST || codes.len() > MOST || fonts.len() > MOST || borders.len() > MOST {
                return Err(DAMAGED);
            }
        }
        let there = !all.is_empty();
        if !there {
            all.push(plain);
            ids.push(0);
        }
        Ok(Styles { of_file: all.len(), all, added: Vec::new(), ids, codes, new_codes: Vec::new(), there })
    }

    pub(crate) fn get(&self, n: u32) -> Style {
        self.all.get(n as usize).copied().unwrap_or(self.all[0])
    }

    /// Style `like` with the format `id`: there already, or one more. None in a
    /// file that has no styles
    pub(crate) fn with(&mut self, like: u32, id: u32) -> Option<u32> {
        let like = if (like as usize) < self.all.len() { like } else { 0 };
        if self.there && self.ids[like as usize] == id {
            return Some(like);
        }
        self.dressed(like, Look { format: Some(id), ..Look::default() })
    }

    /// Style `like` with this look: there already, or one more. None in a file
    /// that has no styles, or too many
    pub(crate) fn dressed(&mut self, like: u32, look: Look) -> Option<u32> {
        if !self.there {
            return None;
        }
        let like = if (like as usize) < self.all.len() { like } else { 0 };
        let (root, was) = self.made(like).unwrap_or((like, Look::default()));
        let mut look = look.over(was);
        look.format = look.format.filter(|id| *id != self.ids[root as usize]);
        // what it has already is no change
        let own = self.all[root as usize];
        look.size = look.size.filter(|n| *n != own.size);
        for (new, had) in look.edges.iter_mut().zip(own.edges) {
            *new = new.filter(|l| l.is_some() || had);
        }
        if look == Look::default() {
            return Some(root);
        }
        if let Some(i) = self.added.iter().position(|a| *a == (root, look)) {
            return Some((self.of_file + i) as u32);
        }
        if self.all.len() >= MOST {
            return None;
        }
        self.added.push((root, look));
        let id = look.format.unwrap_or(self.ids[root as usize]);
        self.ids.push(id);
        self.all.push(Style { shape: self.shape_of(id), locked: own.locked, size: look.size.unwrap_or(own.size), edges: std::array::from_fn(|i| look.edges[i].map_or(own.edges[i], |l| l.is_some())) });
        Some(self.all.len() as u32 - 1)
    }

    /// The number of the format that writes numbers so in a cell of style `n`;
    /// None where it stays as it is
    pub(crate) fn numbers(&mut self, n: u32, to: Numbers, shown: usize) -> Option<u32> {
        let id = self.format(n);
        let code = match to {
            Numbers::General => return Some(0),
            Numbers::Number => return Some(4),
            Numbers::Percent => return Some(10),
            Numbers::Date => return Some(14),
            Numbers::Time => return Some(20),
            Numbers::Text => return Some(49),
            // with their sign as words: Excel writes its own numbers for money in the money of the computer
            Numbers::Dollars => r##""$"#,##0.00"##.to_string(),
            Numbers::Euros => r##""€"#,##0.00"##.to_string(),
            Numbers::Pounds => r##""£"#,##0.00"##.to_string(),
            Numbers::More | Numbers::Fewer => decimals(self.codes.get(&id).map(String::as_str).or_else(|| code_of(id))?, to == Numbers::More, shown)?,
        };
        if let Some(id) = (0..=11).find(|id| !self.codes.contains_key(id) && code_of(*id) == Some(&code)).or_else(|| self.codes.iter().find(|(_, c)| **c == code).map(|(id, _)| *id)) {
            return Some(id);
        }
        let id = self.codes.keys().next_back().map_or(164, |id| id.saturating_add(1).max(164));
        self.codes.insert(id, code);
        self.new_codes.push(id);
        Some(id)
    }

    /// The one from this file a style was made from, and what differs
    fn made(&self, n: u32) -> Option<(u32, Look)> {
        (n as usize).checked_sub(self.of_file).and_then(|i| self.added.get(i)).copied()
    }
    /// Whether `new`, read from what was written, has them all
    pub(crate) fn same(&self, new: &Styles) -> bool {
        self.ids == new.ids && self.all.iter().zip(&new.all).all(|(a, b)| (a.shape, a.locked, a.edges, a.size) == (b.shape, b.locked, b.edges, b.size))
    }
    pub(crate) fn is_new(&self, n: u32) -> bool {
        self.made(n).is_some()
    }
    pub(crate) fn told(&self, style: u32) -> Option<Made> {
        self.made(style).map(|(like, look)| Made { style, like, look, code: look.format.filter(|id| self.new_codes.contains(id)).and_then(|id| self.codes.get(&id).cloned()) })
    }

    /// The file's styles with those added at the end, and the letters, grounds
    /// and formats they need
    pub(crate) fn write(&self, xml: &str) -> Result<String, Refused> {
        let mut t = Tags::new(xml);
        let (mut root, mut formats) = (None, None);
        let (mut fonts, mut fills, mut borders, mut looks) = (List::default(), List::default(), List::default(), List::default());
        // where a list goes that the file has not got: before the first of those that come after it
        let mut after: Vec<(&str, usize)> = Vec::new();
        while let Some(tag) = t.next()? {
            if tag.open || tag.name == "styleSheet" {
                after.push((tag.name, tag.from));
            }
            match tag.name {
                "styleSheet" if tag.open => root = Some(tag),
                "numFmts" if tag.open && formats.is_none() => formats = Some((tag, t.past(&tag)?)),
                "fonts" if tag.open => fonts = List::read(&mut t, tag, "font")?,
                "fills" if tag.open => fills = List::read(&mut t, tag, "fill")?,
                "borders" if tag.open => borders = List::read(&mut t, tag, "border")?,
                "cellXfs" if tag.open => looks = List::read(&mut t, tag, "xf")?,
                // looks of tables and rules have letters and grounds too: not these
                "dxfs" | "cellStyleXfs" if tag.open => {
                    t.past(&tag)?;
                }
                _ => {}
            }
        }
        let root = root.ok_or(DAMAGED)?;
        let p = root.prefix;
        fonts.begin(&[format!(r#"<{p}font><{p}sz val="11"/><{p}name val="Calibri"/><{p}family val="2"/></{p}font>"#)]);
        fills.begin(&["none", "gray125"].map(|k| format!(r#"<{p}fill><{p}patternFill patternType="{k}"/></{p}fill>"#)));
        borders.begin(&[format!("<{p}border>{}</{p}border>", SIDES.map(|s| format!("<{p}{s}/>")).concat())]);
        let mut more = Vec::new();
        for (like, look) in &self.added {
            let (tag, to) = *looks.items.get(*like as usize).ok_or(DAMAGED)?;
            let mut changes = Vec::new();
            if let Some(id) = look.format {
                changes.extend([("numFmtId", Some(id.to_string())), ("applyNumberFormat", Some("1".into()))]);
            }
            if look.bold.is_some() || look.italic.is_some() || look.under.is_some() || look.colour.is_some() || look.size.is_some() {
                let n = fonts.add(lettered(xml, fonts.items.get(tag.num("fontId").unwrap_or(0) as usize).copied(), p, look)?);
                changes.extend([("fontId", Some(n.to_string())), ("applyFont", Some("1".into()))]);
            }
            if let Some(ground) = look.ground {
                let one = ground.map_or(format!(r#"<{p}fill><{p}patternFill patternType="none"/></{p}fill>"#), |c| format!(r#"<{p}fill><{p}patternFill patternType="solid"><{p}fgColor rgb="{}"/><{p}bgColor indexed="64"/></{p}patternFill></{p}fill>"#, hex(c)));
                changes.extend([("fillId", Some(fills.add(one).to_string())), ("applyFill", Some("1".into()))]);
            }
            if look.edges.iter().any(|e| e.is_some()) {
                let n = borders.add(edged(xml, borders.items.get(tag.num("borderId").unwrap_or(0) as usize).copied(), p, look)?);
                changes.extend([("borderId", Some(n.to_string())), ("applyBorder", Some("1".into()))]);
            }
            let mut inner = if tag.close { String::new() } else { xml[tag.to..to].to_string() };
            if let Some(across) = look.across {
                changes.push(("applyAlignment", Some("1".into())));
                let side = across.map(|a| a.name().to_string());
                let mut own = Tags::new(&inner);
                let there = loop {
                    match own.next()? {
                        Some(a) if a.name == "alignment" && a.open => break Some((a.with(&[("horizontal", side.clone()), ("indent", None)], a.close), a.from, a.to)),
                        Some(_) => {}
                        None => break None,
                    }
                };
                inner = match (there, side) {
                    (Some((new, from, to)), _) => [&inner[..from], &new, &inner[to..]].concat(),
                    (None, Some(s)) => format!(r#"<{p}alignment horizontal="{s}"/>{inner}"#),
                    (None, None) => inner,
                };
            }
            if tag.close && !inner.is_empty() {
                inner.push_str(&format!("</{p}xf>"));
            }
            more.push(format!("{}{inner}", tag.with(&changes, inner.is_empty())));
        }
        looks.more = more;
        // from the last to the first, so that the places before stay
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        const ORDER: [&str; 5] = ["fonts", "fills", "borders", "cellStyleXfs", "cellXfs"];
        for (i, list) in [&fonts, &fills, &borders].into_iter().enumerate() {
            let place = after.iter().find(|(n, _)| ORDER[i + 1..].contains(n)).ok_or(DAMAGED)?.1;
            edits.extend(list.written(p, ORDER[i], place)?);
        }
        edits.extend(looks.written(p, "cellXfs", 0)?);
        if !self.new_codes.is_empty() {
            let own: String = self.new_codes.iter().filter_map(|id| Some(format!(r#"<{p}numFmt numFmtId="{id}" formatCode="{}"/>"#, crate::xml::escaped(self.codes.get(id)?)))).collect();
            match formats {
                Some((tag, to)) => {
                    let n = xml[tag.to..to].matches("numFmtId").count() + self.new_codes.len();
                    edits.push((tag.from, tag.to, tag.with(&[("count", Some(n.to_string()))], false)));
                    let end = if tag.close { tag.to } else { tag.to + xml[tag.to..to].rfind("</").ok_or(DAMAGED)? };
                    edits.push((end, end, if tag.close { format!("{own}</{p}numFmts>") } else { own }));
                }
                None => edits.push((root.to, root.to, format!(r#"<{p}numFmts count="{}">{own}</{p}numFmts>"#, self.new_codes.len()))),
            }
        }
        // (one put in where another ends comes after it)
        edits.sort_by_key(|e| (e.0, e.1));
        let (mut out, mut done) = (String::with_capacity(xml.len() + 4096), 0);
        for (from, to, new) in edits {
            out.push_str(&xml[done..from]);
            out.push_str(&new);
            done = to;
        }
        out.push_str(&xml[done..]);
        Ok(out)
    }
}

/// A list of the styles, `<fonts count="2">…</fonts>`: each one's tag and where
/// it ends, and those to be added
#[derive(Default)]
struct List<'a> {
    open: Option<Tag<'a>>,
    end: usize,
    items: Vec<(Tag<'a>, usize)>,
    more: Vec<String>,
    /// how many of `more` are there only for a list that had none
    first: usize,
}
impl<'a> List<'a> {
    fn read(t: &mut Tags<'a>, open: Tag<'a>, name: &str) -> Result<List<'a>, Refused> {
        let (mut items, mut end) = (Vec::new(), open.to);
        while let Some(tag) = if open.close { None } else { Some(t.next()?.ok_or(DAMAGED)?) } {
            if tag.name == open.name && !tag.open {
                end = tag.from;
                break;
            }
            let to = if tag.open { t.past(&tag)? } else { tag.to };
            if tag.open && tag.name == name {
                items.push((tag, to));
            }
        }
        Ok(List { open: Some(open), end, items, more: Vec::new(), first: 0 })
    }
    // the ones every file begins with, where this one has none: a look that names none means the first
    fn begin(&mut self, usual: &[String]) {
        if self.items.is_empty() {
            (self.more, self.first) = (usual.to_vec(), usual.len());
        }
    }
    // its number, whether there was one like it or not
    fn add(&mut self, one: String) -> usize {
        let i = self.more.iter().position(|m| *m == one).unwrap_or_else(|| {
            self.more.push(one);
            self.more.len() - 1
        });
        self.items.len() + i
    }
    fn written(&self, p: &str, name: &str, place: usize) -> Result<Vec<(usize, usize, String)>, Refused> {
        if self.more.len() == self.first {
            return Ok(Vec::new());
        }
        let Some(open) = self.open else {
            return Ok(vec![(place, place, format!(r#"<{p}{name} count="{}">{}</{p}{name}>"#, self.more.len(), self.more.concat()))]);
        };
        let count = open.with(&[("count", Some((self.items.len() + self.more.len()).to_string()))], false);
        let more = self.more.concat();
        Ok(if open.close { vec![(open.from, open.to, format!("{count}{more}</{}{}>", open.prefix, open.name))] } else { vec![(open.from, open.to, count), (self.end, self.end, more)] })
    }
}

fn hex([r, g, b]: Colour) -> String {
    format!("FF{r:02X}{g:02X}{b:02X}")
}

// letters like those of `font`, but for what the look changes; Excel wants
// their parts in this order
fn lettered(xml: &str, font: Option<(Tag, usize)>, p: &str, look: &Look) -> Result<String, Refused> {
    const ORDER: [&str; 15] = ["b", "i", "strike", "condense", "extend", "outline", "shadow", "u", "vertAlign", "sz", "color", "name", "family", "charset", "scheme"];
    let mut parts: Vec<(&str, String)> = Vec::new();
    if let Some((tag, to)) = font.filter(|f| !f.0.close) {
        let mut t = Tags::new(&xml[..to]);
        t.at = tag.to;
        while let Some(x) = t.next()?.filter(|x| x.open) {
            let end = t.past(&x)?;
            parts.push((x.name, xml[x.from..end].to_string()));
        }
    }
    let mut put = |name: &'static str, new: Option<Option<String>>| {
        if let Some(new) = new {
            parts.retain(|(n, _)| *n != name);
            parts.extend(new.map(|x| (name, x)));
        }
    };
    put("b", look.bold.map(|on| on.then(|| format!("<{p}b/>"))));
    put("i", look.italic.map(|on| on.then(|| format!("<{p}i/>"))));
    put("u", look.under.map(|on| on.then(|| format!("<{p}u/>"))));
    put("sz", look.size.map(|n| Some(format!(r#"<{p}sz val="{}"/>"#, f64::from(n) / 2.0))));
    put("color", look.colour.map(|c| c.map(|c| format!(r#"<{p}color rgb="{}"/>"#, hex(c)))));
    parts.sort_by_key(|(n, _)| ORDER.iter().position(|o| o == n).unwrap_or(ORDER.len()));
    Ok(format!("<{p}font>{}</{p}font>", parts.into_iter().map(|x| x.1).collect::<String>()))
}

// the lines of `border`, but for the sides the look changes; Excel wants its
// parts in this order
fn edged(xml: &str, border: Option<(Tag, usize)>, p: &str, look: &Look) -> Result<String, Refused> {
    const ORDER: [&str; 11] = ["start", "left", "end", "right", "top", "bottom", "diagonal", "vertical", "horizontal", "extLst", ""];
    let mut parts: Vec<(&str, String)> = SIDES.map(|s| (s, format!("<{p}{s}/>"))).to_vec();
    let mut open = format!("<{p}border>");
    if let Some((tag, to)) = border {
        open = tag.with(&[], false);
        let mut t = Tags::new(&xml[..to]);
        t.at = tag.to;
        while let Some(x) = if tag.close { None } else { t.next()?.filter(|x| x.open) } {
            let end = t.past(&x)?;
            parts.retain(|(n, _)| *n != x.name);
            parts.push((x.name, xml[x.from..end].to_string()));
        }
    }
    for (side, new) in SIDES.into_iter().zip(look.edges) {
        let Some(new) = new else { continue };
        parts.retain(|(n, _)| *n != side);
        parts.push((side, match new {
            None => format!("<{p}{side}/>"),
            Some(l) => format!(r#"<{p}{side} style="{}"><{p}color indexed="64"/></{p}{side}>"#, if l == Line::Thin { "thin" } else { "medium" }),
        }));
    }
    parts.sort_by_key(|(n, _)| ORDER.iter().position(|o| o == n).unwrap_or(ORDER.len()));
    Ok(format!("{open}{}</{p}border>", parts.into_iter().map(|x| x.1).collect::<String>()))
}
