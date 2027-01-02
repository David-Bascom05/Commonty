//! Templates: pages with their places, words and stickers ready. Each is data
//! from `templates.json`, read strictly: what it says beyond this is refused,
//! it holds no code, and every sticker and font it names came with the app,
//! so nothing is fetched for one.
use crate::model::{Area, Border, Ground, Page};
use commonty_photos_pieces::{Piece, What};
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub id: String,
    pub name: String,
    /// where it is shown among the others
    pub group: String,
    /// for how many photos it is meant: any number fits
    pub least: u32,
    pub most: u32,
    /// the size it is made for
    pub size: String,
    /// its pages by their shape: the one nearest to the collage's is taken
    pub shapes: Vec<Shape>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    /// width for a height of 1
    pub aspect: f32,
    pub areas: Vec<Area>,
    #[serde(default)]
    pub pieces: Vec<Piece>,
    pub ground: Ground,
    #[serde(default)]
    pub gap: f32,
    #[serde(default)]
    pub edge: f32,
    #[serde(default)]
    pub round: f32,
    #[serde(default)]
    pub border: Option<Border>,
}

static ALL: LazyLock<Vec<Template>> = LazyLock::new(|| read(include_str!("templates.json")).unwrap_or_default());

fn read(json: &str) -> Result<Vec<Template>, String> {
    let all: Vec<Template> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    for t in &all {
        crate::Size::read(&t.size)?;
        if t.shapes.is_empty() { return Err(format!("{}: no page", t.id)); }
        for s in &t.shapes {
            let page = Page { id: "a".into(), template: Some(t.id.clone()), areas: s.areas.clone(), ground: s.ground.clone(), gap: s.gap, edge: s.edge, round: s.round, border: s.border.clone(), ..Page::default() };
            crate::Collage { title: String::new(), size: crate::Size::px(1000.0, 1000.0), pages: vec![page], made: 0, changed: 0, other: Default::default() }.check().map_err(|e| format!("{}: {e}", t.id))?;
            for p in &s.pieces {
                // (a month of 0 is the one it is made in)
                if !matches!(p.what, What::Month(_)) { p.check().map_err(|e| format!("{}: {e}", t.id))?; }
                let here = match &p.what { What::Sticker(s) => s.of.starts_with("set:") && s.other.is_empty(), What::Words(w) => w.other.is_empty(), What::Month(m) => m.other.is_empty(), What::Newer(_) => false };
                if !here { return Err(format!("{}: something the app does not hold", t.id)); }
            }
        }
    }
    Ok(all)
}

pub fn templates() -> &'static [Template] { &ALL }
pub fn template(id: &str) -> Option<&'static Template> { ALL.iter().find(|t| t.id == id) }

/// What a template's words may say of the collage: "{title}", "{dates}", "{year}".
#[derive(Clone, Debug, Default)]
pub(crate) struct Facts { pub title: String, pub from: i64, pub to: i64, pub now: i64 }

impl Template {
    pub(crate) fn shape(&self, aspect: f32) -> &Shape {
        let far = |s: &&Shape| (s.aspect.ln() - aspect.ln()).abs();
        // `read` leaves none without a shape
        self.shapes.iter().min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(&self.shapes[0])
    }
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
// the day a moment is in, without its zone: year, month, day (Hinnant's sum)
fn day(t: i64) -> (i32, u8, u8) {
    let z = t.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    ((yoe + era * 400 + i64::from(m <= 2)) as i32, m as u8, (doy - (153 * mp + 2) / 5 + 1) as u8)
}

impl Facts {
    fn dates(&self) -> String {
        let (a, b) = (day(self.from), day(self.to));
        let name = |m: u8| MONTHS[usize::from(m.clamp(1, 12)) - 1];
        match () {
            _ if a == b => format!("{} {} {}", a.2, name(a.1), a.0),
            _ if (a.0, a.1) == (b.0, b.1) => format!("{}–{} {} {}", a.2, b.2, name(a.1), a.0),
            _ if a.0 == b.0 => format!("{} – {} {}", name(a.1), name(b.1), a.0),
            _ => format!("{} – {}", a.0, b.0),
        }
    }
    /// A template's piece with its words said. Words that ask for a title
    /// there is none for say what stands after the bar: "{title|Our holiday}".
    pub(crate) fn say(&self, mut p: Piece, by: &str) -> Piece {
        p.by = Some(by.into());
        match &mut p.what {
            What::Words(w) => {
                if let Some((inner, before, after)) = w.text.find("{title|").and_then(|i| { let rest = &w.text[i + 7..]; let j = rest.find('}')?; Some((rest[..j].to_string(), w.text[..i].to_string(), rest[j + 1..].to_string())) }) {
                    let said = if self.title.trim().is_empty() { inner } else { self.title.trim().to_string() };
                    w.text = format!("{before}{said}{after}");
                }
                w.text = w.text.replace("{dates}", &self.dates()).replace("{year}", &day(self.to).0.to_string());
            }
            What::Month(m) if m.month == 0 => { let (y, mo, _) = day(self.now); (m.year, m.month) = (y, mo); }
            _ => {}
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_template_reads_and_is_named_once() {
        let all = read(include_str!("templates.json")).unwrap();
        assert!(all.len() >= 15, "{}", all.len());
        let mut ids: Vec<_> = all.iter().map(|t| &t.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), all.len());
        // its fonts came with the app
        for t in &all { for s in &t.shapes { for p in &s.pieces {
            let font = match &p.what { What::Words(w) => &w.font, What::Month(m) => &m.font, _ => continue };
            assert!(commonty_fonts::bytes(font, 400, &commonty_fonts::Bare).is_some(), "{}: {font}", t.id);
        } } }
    }

    // a template is data: one that names a picture elsewhere, or holds
    // anything but what is known, is refused whole
    #[test]
    fn a_template_holds_no_code_and_fetches_nothing() {
        let made = |area: &str, piece: &str, more: &str| format!(r##"[{{"id":"a","name":"A","group":"G","least":1,"most":9,"size":"square"{more},"shapes":[{{"aspect":1,"areas":[{area}],"pieces":[{piece}],"ground":{{"kind":"color","color":"#FFFFFF"}}}}]}}]"##);
        let area = r##"{"at":{"x":0,"y":0,"w":1,"h":1}}"##;
        let sticker = |of: &str| format!(r##"{{"kind":"sticker","of":"{of}","at":{{"x":0.5,"y":0.5,"w":0.2}}}}"##);
        read(&made(area, &sticker("set:heart"), "")).unwrap();
        for bad in [made(area, &sticker("https://example.com/a.png"), ""), made(area, &sticker(&format!("pic:{}", "a".repeat(64))), ""),
            made(area, r##"{"kind":"script","src":"x","at":{"x":0.5,"y":0.5}}"##, ""), made(area, r##"{"kind":"words","text":"a","size":0.1,"href":"https://example.com","at":{"x":0.5,"y":0.5}}"##, ""), made(area, "", r##","onload":"x()""##),
            made(r##"{"at":{"x":0,"y":0,"w":1,"h":1},"url":"x"}"##, "", "")] { assert!(read(&bad).is_err(), "{bad}"); }
    }

    #[test]
    fn dates_are_said_as_short_as_they_can_be() {
        let f = |from: i64, to: i64| Facts { from, to, ..Facts::default() }.dates();
        let d = 86_400;
        assert_eq!(day(0), (1970, 1, 1));
        assert_eq!(day(1_709_164_800), (2024, 2, 29));
        assert_eq!(f(0, d / 2), "1 January 1970");
        assert_eq!(f(0, 3 * d), "1–4 January 1970");
        assert_eq!(f(0, 40 * d), "January – February 1970");
        assert_eq!(f(0, 400 * d), "1970 – 1971");
    }
}
