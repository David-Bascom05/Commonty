//! How cells look, as far as typing needs it: what a number is written as,
//! and whether a cell is locked. A day typed into a plain cell gives it the
//! look of a day, as Excel does: one more style at the end of the file's
use crate::xml::Tags;
use crate::{Refused, DAMAGED};
use std::collections::HashMap;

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
}

pub(crate) struct Styles {
    pub(crate) all: Vec<Style>,
    /// those of the file; the rest are `added`: like which one, and the number of its format
    of_file: usize,
    pub(crate) added: Vec<(u32, u32)>,
    ids: Vec<u32>,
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

impl Styles {
    /// The number of a style's format
    pub(crate) fn format(&self, n: u32) -> u32 {
        self.ids.get(n as usize).copied().or_else(|| self.made(n).map(|m| m.1)).unwrap_or(0)
    }
    /// Whether a format of this number, used in the file, writes days
    pub(crate) fn is_day(&self, id: u32) -> bool {
        self.ids.iter().position(|i| *i == id).is_some_and(|i| matches!(self.all[i].shape, Shape::Date | Shape::Both))
    }
    pub(crate) fn read(xml: Option<&str>) -> Result<Styles, Refused> {
        let plain = Style { shape: Shape::General, locked: true };
        let (mut own, mut all, mut ids, mut inside) = (HashMap::new(), Vec::new(), Vec::new(), false);
        let mut t = Tags::new(xml.unwrap_or_default());
        while let Some(tag) = t.next()? {
            match tag.name {
                "numFmt" if tag.open => {
                    if let (Some(id), Some(code)) = (tag.num("numFmtId"), tag.attr("formatCode")) {
                        own.insert(id, shape(&code));
                    }
                }
                "cellXfs" => inside = tag.open && !tag.close,
                "xf" if inside && tag.open => {
                    let id = tag.num("numFmtId").unwrap_or(0);
                    ids.push(id);
                    all.push(Style { shape: own.get(&id).copied().unwrap_or_else(|| built_in(id)), locked: true });
                }
                "protection" if inside && tag.open && tag.on("locked") == Some(false) => {
                    if let Some(s) = all.last_mut() {
                        s.locked = false;
                    }
                }
                _ => {}
            }
            if all.len() > MOST {
                return Err(DAMAGED);
            }
        }
        let there = !all.is_empty();
        if !there {
            all.push(plain);
            ids.push(0);
        }
        Ok(Styles { of_file: all.len(), all, added: Vec::new(), ids, there })
    }

    pub(crate) fn get(&self, n: u32) -> Style {
        self.all.get(n as usize).copied().unwrap_or(self.all[0])
    }

    /// Style `like` with the format `id`: there already, or one more. None in a
    /// file that has no styles
    pub(crate) fn with(&mut self, like: u32, id: u32) -> Option<u32> {
        if !self.there {
            return None;
        }
        let like = if (like as usize) < self.all.len() { like } else { 0 };
        if self.ids[like as usize] == id {
            return Some(like);
        }
        if let Some(i) = self.added.iter().position(|a| *a == (like, id)) {
            return Some((self.of_file + i) as u32);
        }
        if self.all.len() >= MOST {
            return None;
        }
        self.added.push((like, id));
        let shape = self.ids[..self.of_file].iter().position(|i| *i == id).map_or_else(|| built_in(id), |i| self.all[i].shape);
        self.ids.push(id);
        self.all.push(Style { shape, locked: self.all[like as usize].locked });
        Some(self.all.len() as u32 - 1)
    }

    /// The one from this file a style was made from, and its format
    pub(crate) fn made(&self, n: u32) -> Option<(u32, u32)> {
        (n as usize).checked_sub(self.of_file).and_then(|i| self.added.get(i)).map(|(like, id)| (self.root(*like), *id))
    }
    fn root(&self, n: u32) -> u32 {
        self.made(n).map_or(n, |(like, _)| like)
    }

    /// The file's styles with those added at the end
    pub(crate) fn write(&self, xml: &str) -> Result<String, Refused> {
        let (mut t, mut inside, mut own, mut open, mut end) = (Tags::new(xml), false, Vec::new(), None, None);
        while let Some(tag) = t.next()? {
            if tag.name == "cellXfs" {
                inside = tag.open && !tag.close;
                if tag.open { open = Some(tag) } else { end = Some(tag.from) }
            } else if inside && tag.name == "xf" && tag.open {
                let to = t.past(&tag)?;
                own.push((tag, to));
            }
        }
        let (open, end) = (open.ok_or(DAMAGED)?, end.ok_or(DAMAGED)?);
        let mut more = String::new();
        for i in 0..self.added.len() {
            let (like, id) = self.made((self.of_file + i) as u32).ok_or(DAMAGED)?;
            let (tag, to) = own.get(like as usize).ok_or(DAMAGED)?;
            more.push_str(&tag.with(&[("numFmtId", Some(id.to_string())), ("applyNumberFormat", Some("1".into()))], tag.close));
            more.push_str(&xml[tag.to..*to]);
        }
        let count = open.with(&[("count", Some(self.all.len().to_string()))], false);
        Ok([&xml[..open.from], &count, &xml[open.to..end], &more, &xml[end..]].concat())
    }
}
