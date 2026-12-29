//! A page as a PDF (docs/design/pages.md, Export): ours, with no PDF
//! library. Words are in the standard Helvetica every reader has, so no font is
//! embedded and nothing is fetched. What its Latin-1 lacks, emoji and other
//! scripts, is a small picture each, which the window draws with the system's
//! fonts and gives along (`signs`, `Signs`); a reader is told its words, to
//! search and copy. One without its picture is a `?` rather than a wrong
//! glyph. Pages of A4
use serde_json::Value;
use std::collections::BTreeMap;

const W: f32 = 595.0;
const H: f32 = 842.0;
const MARGIN: f32 = 56.0;
/// The most pages a document is cut into (a limit, not a promise of length)
pub const MAX_PAGES: usize = 500;
/// The most different pictures of letters in a document, and the bytes of one
pub const MAX_SIGNS: usize = 3000;
const MAX_SIGN: usize = 300_000;
// a picture of letters is this high, and its letters stand this far up in it, in sizes
const TALL: f32 = 1.3;
const UP: f32 = 0.3;

/// The person's own emoji in the text are these characters: (file, name) by place
pub const OWN: u32 = 0xF_0000;

/// A character in WinAnsi (the PDF's Latin-1), if it is there
fn win_ansi(c: char) -> Option<u8> {
    Some(match c {
        '\u{2022}' => 0x95,
        '\u{2013}' => 0x96,
        '\u{2014}' => 0x97,
        '\u{2018}' => 0x91,
        '\u{2019}' => 0x92,
        '\u{201c}' => 0x93,
        '\u{201d}' => 0x94,
        '\u{20ac}' => 0x80,
        c if (' '..='~').contains(&c) || ('\u{a1}'..='\u{ff}').contains(&c) => c as u8,
        '\u{a0}' => b' ',
        _ => return None,
    })
}

fn escape(text: &str) -> Vec<u8> {
    let mut o = vec![];
    for c in text.chars() {
        match win_ansi(c).unwrap_or(b'?') {
            b'(' => o.extend_from_slice(b"\\("),
            b')' => o.extend_from_slice(b"\\)"),
            b'\\' => o.extend_from_slice(b"\\\\"),
            b => o.push(b),
        }
    }
    o
}

// how wide Helvetica's letters are, in thousandths of the size, from the space on
#[rustfmt::skip]
const PLAIN: [u16; 224] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278,
    584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944,
    667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500,
    278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584, 0, 556, 0, 222, 556, 333, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0,
    0, 222, 222, 333, 333, 350, 556, 1000, 333, 1000, 500, 333, 944, 0, 500, 667, 278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556,
    584, 333, 737, 552, 400, 549, 333, 333, 333, 576, 537, 333, 333, 333, 365, 556, 834, 834, 834, 611, 667, 667, 667, 667, 667, 667, 1000, 722,
    667, 667, 667, 667, 278, 278, 278, 278, 722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611, 556, 556, 556, 556,
    556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278, 278, 556, 556, 556, 556, 556, 556, 556, 549, 611, 556, 556, 556, 556, 500, 556, 500,
];
#[rustfmt::skip]
const BOLD: [u16; 224] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333,
    584, 584, 584, 611, 975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944,
    667, 667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556,
    333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584, 0, 556, 0, 278, 556, 500, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0,
    0, 278, 278, 500, 500, 350, 556, 1000, 333, 1000, 556, 333, 944, 0, 500, 667, 278, 333, 556, 556, 556, 556, 280, 556, 333, 737, 370, 556,
    584, 333, 737, 552, 400, 549, 333, 333, 333, 576, 556, 333, 333, 333, 365, 556, 834, 834, 834, 611, 722, 722, 722, 722, 722, 722, 1000, 722,
    667, 667, 667, 667, 278, 278, 278, 278, 722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611, 556, 556, 556, 556,
    556, 556, 889, 556, 556, 556, 556, 556, 278, 278, 278, 278, 611, 611, 611, 611, 611, 611, 611, 549, 611, 611, 611, 611, 611, 556, 611, 556,
];

/// The pictures the window drew, by what is on them and whether it is bold
#[derive(Default)]
pub struct Signs(BTreeMap<(String, bool), Sign>, BTreeMap<String, Sign>);
// `at`: its place among them
struct Sign { at: usize, jpeg: Vec<u8>, w: u16, h: u16, grey: bool }

impl Signs {
    /// Takes one, if it is a JPEG of a size to use
    pub fn put(&mut self, what: &str, bold: bool, jpeg: Vec<u8>) {
        let Some((w, h, colours)) = jpeg_size(&jpeg) else { return };
        if jpeg.len() > MAX_SIGN || self.0.len() >= MAX_SIGNS || w == 0 || h == 0 || !matches!(colours, 1 | 3) { return; }
        let key = (what.to_string(), bold);
        let at = self.0.get(&key).map_or(self.0.len(), |s| s.at);
        self.0.insert(key, Sign { at, jpeg, w, h, grey: colours == 1 });
    }
    /// Takes a picture that stands in the page, by its name there (pages_pictures.rs)
    pub fn picture(&mut self, key: &str, jpeg: Vec<u8>) {
        let Some((w, h, colours)) = jpeg_size(&jpeg) else { return };
        if w == 0 || h == 0 || !matches!(colours, 1 | 3) || self.1.contains_key(key) { return; }
        let at = self.1.len();
        self.1.insert(key.to_string(), Sign { at, jpeg, w, h, grey: colours == 1 });
    }
}

// width, height and colours, as its frame header has them
fn jpeg_size(b: &[u8]) -> Option<(u16, u16, u8)> {
    if !b.starts_with(&[0xff, 0xd8]) || !b.ends_with(&[0xff, 0xd9]) { return None; }
    let mut at = 2;
    loop {
        let (m, long) = (b.get(at..at + 2)?, u16::from_be_bytes(b.get(at + 2..at + 4)?.try_into().ok()?) as usize);
        if m[0] != 0xff || long < 2 { return None; }
        // (every start of a frame but those that are other tables)
        if (0xc0..=0xcf).contains(&m[1]) && ![0xc4, 0xc8, 0xcc].contains(&m[1]) {
            let f = b.get(at + 4..at + 10)?;
            return Some((u16::from_be_bytes([f[3], f[4]]), u16::from_be_bytes([f[1], f[2]]), f[5]));
        }
        at += 2 + long;
    }
}

#[derive(Clone, PartialEq, Debug)]
enum Part { Words(String), Sign(String) }

// what goes on the sign before it: a joiner, a look, a skin, an accent
fn joins(c: char) -> bool {
    matches!(c as u32, 0xfe00..=0xfe0f | 0x200d | 0x20e3 | 0x1f3fb..=0x1f3ff | 0xe0020..=0xe007f | 0x300..=0x36f)
}
// a letter of a script that is written in words, and so drawn in words
fn wordy(c: char) -> bool { matches!(c as u32, 0x100..=0x1fff | 0xfb1d..=0xfefc) && !joins(c) }
fn flag(c: char) -> bool { matches!(c as u32, 0x1f1e6..=0x1f1ff) }
fn own(c: char) -> bool { matches!(c as u32, 0xf_0000..=0xf_fffd) }
// a longer one is drawn in more, so that a line can end in it
const LONG: usize = 24;

// a text as what Helvetica has and what is drawn
fn parts(text: &str) -> Vec<Part> {
    let mut out: Vec<Part> = vec![];
    let words = |out: &mut Vec<Part>, c: char| match out.last_mut() {
        Some(Part::Words(w)) => w.push(c),
        _ => out.push(Part::Words(c.to_string())),
    };
    for (i, word) in text.split(' ').enumerate() {
        if i > 0 { words(&mut out, ' '); }
        // a word is of one look
        if word.chars().any(wordy) && !word.chars().any(own) && word.chars().count() <= LONG { out.push(Part::Sign(word.to_string())); continue; }
        // whether the last part is of this word, and may take more
        let mut open = false;
        for c in word.chars() {
            if win_ansi(c).is_some() { words(&mut out, c); open = false; continue; }
            if let (true, Some(Part::Sign(s))) = (open, out.last_mut()) {
                let last = s.chars().next_back().unwrap_or(' ');
                if !own(c) && !own(last) && (joins(c) || last == '\u{200d}' || flag(c) && s.chars().count() == 1 && flag(last)
                    || wordy(c) && wordy(last) && s.chars().count() < LONG) { s.push(c); continue; }
            }
            // "1" and what makes a key of it
            let mut sign = String::new();
            if let (true, Some(Part::Words(w))) = (joins(c), out.last_mut()) {
                if w.ends_with(|c| c != ' ') { sign.extend(w.pop()); }
                if w.is_empty() { out.pop(); }
            }
            sign.push(c);
            out.push(Part::Sign(sign));
            open = true;
        }
    }
    out
}

/// What a document is made with: the names of the person's own emoji in it, and the pictures
pub struct With<'a> { pub own: &'a [(String, String)], pub signs: &'a Signs }

impl With<'_> {
    // what the window calls a sign, and the words it stands for
    fn named<'s>(&'s self, s: &'s str) -> (&'s str, &'s str) {
        let i = s.chars().next().filter(|c| own(*c)).map(|c| (c as u32 - OWN) as usize);
        i.and_then(|i| self.own.get(i)).map_or((s, s), |(file, name)| (file, name))
    }
    fn sign(&self, s: &str, bold: bool) -> Option<&Sign> { self.signs.0.get(&(self.named(s).0.to_string(), bold)) }
    fn wide(&self, p: &Part, size: f32, bold: bool) -> f32 {
        let letters = |t: &str| t.chars().map(|c| f32::from(if bold { BOLD } else { PLAIN }[usize::from(win_ansi(c).unwrap_or(b'?') - 32)])).sum::<f32>() * size / 1000.0;
        match p {
            Part::Words(w) => letters(w),
            Part::Sign(s) => self.sign(s, bold).map_or_else(|| letters(self.named(s).1), |x| f32::from(x.w) / f32::from(x.h) * TALL * size),
        }
    }
    // lines no wider than `width` points at `size`, breaking at spaces
    fn wrap(&self, text: &str, size: f32, bold: bool, width: f32) -> Vec<Vec<Part>> {
        let mut out = vec![];
        let space = self.wide(&Part::Words(" ".into()), size, bold);
        // (a tab is four spaces, and nothing else that cannot be seen is a letter)
        let text: String = text.replace('\t', "    ").chars().filter(|c| *c == '\n' || !c.is_control()).collect();
        for para in text.split('\n') {
            let (mut line, mut long): (Vec<Part>, f32) = (vec![], 0.0);
            for (i, word) in para.split(' ').enumerate() {
                let word = parts(word);
                let w: f32 = word.iter().map(|p| self.wide(p, size, bold)).sum();
                if i > 0 && long + space + w > width && !line.is_empty() { out.push(std::mem::take(&mut line)); long = 0.0; } else if i > 0 { add(&mut line, Part::Words(" ".into())); long += space; }
                if w <= width { for p in word { add(&mut line, p); } long += w; continue; }
                // a word longer than a line is cut
                for p in word {
                    let bits = match p { Part::Words(w) => w.chars().map(|c| Part::Words(c.into())).collect(), sign => vec![sign] };
                    for b in bits {
                        let w = self.wide(&b, size, bold);
                        if long + w > width && !line.is_empty() { out.push(std::mem::take(&mut line)); long = 0.0; }
                        add(&mut line, b);
                        long += w;
                    }
                }
            }
            out.push(line);
        }
        out
    }
}
fn add(line: &mut Vec<Part>, p: Part) {
    match (line.last_mut(), p) { (Some(Part::Words(a)), Part::Words(b)) => a.push_str(&b), (_, p) => line.push(p) }
}

// `gap`: the space above it; `beside`: it stands beside the line before it;
// `rule`: what is drawn with it
#[derive(Default)]
struct Line { size: f32, bold: bool, indent: f32, gap: f32, beside: bool, parts: Vec<Part>, rule: Option<Rule> }
enum Rule {
    Across,
    /// a line of a table's row: how many columns, whether the row ends with it,
    /// whether it is the head, and how high the row is, at its first line
    Row { columns: usize, last: bool, head: bool, high: f32 },
    /// a picture: its place among them, and its size on the page
    Picture { at: usize, wide: f32, high: f32 },
}
// under a picture
const CLEAR: f32 = 4.0;
// (one in a link's card is small)
const CARD: (f32, f32) = (160.0, 110.0);

// a picture as large as on a screen, where that has room
fn picture(b: &Value, depth: usize, with: &With) -> Option<Line> {
    let p = with.signs.1.get(b["picture"].as_str()?)?;
    let indent = 14.0 * depth as f32;
    let most = if b["type"] == "preview" { CARD } else { (W - 2.0 * MARGIN - indent, H - 2.0 * MARGIN - CLEAR - REST) };
    let (w, h) = (f32::from(p.w), f32::from(p.h));
    let by = match b["width"].as_u64() { Some(part) => most.0 * part as f32 / 100.0 / w, None => 0.75 };
    let by = (most.0 / w).min(most.1 / h).min(by);
    let indent = indent + aside(b, most.0 - w * by);
    Some(Line { indent, gap: 6.0, rule: Some(Rule::Picture { at: p.at, wide: w * by, high: h * by }), ..Line::default() })
}
// how far from the left it stands, with so much room beside it
fn aside(b: &Value, room: f32) -> f32 { match b["align"].as_str() { Some("center") => room / 2.0, Some("right") => room, _ => 0.0 } }
// between a table's words and its lines: at the sides, and under a row
const SIDE: f32 = 5.0;
const UNDER: f32 = 6.0;
const REST: f32 = 4.0;
const LEAD: f32 = 1.35;

// A table's rows in columns of one width; where those are too narrow to read, a
// row's cells behind each other
fn table(b: &Value, with: &With) -> Vec<Line> {
    let mut rows = crate::pages_md::cells(b, |c| c["text"].as_str().unwrap_or_default().to_string());
    let n = rows.first().map_or(1, Vec::len).max(1);
    if n > 10 { rows = rows.iter().map(|r| vec![r.join(" | ")]).collect(); }
    let (size, columns) = (if (7..=10).contains(&n) { 8.0 } else { 10.0 }, if n > 10 { 1 } else { n });
    let wide = (W - 2.0 * MARGIN) / columns as f32;
    let mut out = vec![];
    for (i, r) in rows.iter().enumerate() {
        let head = i == 0 && b["table"]["header"] == true;
        let bold = |j: usize| head || (j == 0 && columns == n && b["table"]["side"] == true);
        let cells: Vec<Vec<Vec<Part>>> = r.iter().enumerate().map(|(j, c)| with.wrap(c, size, bold(j), wide - 2.0 * SIDE)).collect();
        let most = cells.iter().map(Vec::len).max().unwrap_or(0);
        for k in 0..most {
            let high = if k == 0 { most as f32 * size * LEAD + UNDER } else { 0.0 };
            for (j, c) in cells.iter().enumerate() {
                out.push(Line { size, bold: bold(j), indent: wide * j as f32 + SIDE, gap: if i + j + k == 0 { 8.0 } else { 0.0 }, beside: j > 0, parts: c.get(k).cloned().unwrap_or_default(),
                    rule: (j == 0).then_some(Rule::Row { columns, last: k + 1 == most, head, high }) });
            }
        }
    }
    out
}

fn lines(title: &str, blocks: &[Value], with: &With) -> Vec<Line> {
    let mut lines: Vec<Line> = vec![];
    let add = |lines: &mut Vec<Line>, size: f32, bold: bool, indent: f32, gap: f32, text: String| {
        for (i, parts) in with.wrap(&text, size, bold, W - 2.0 * MARGIN - indent).into_iter().enumerate() {
            lines.push(Line { size, bold, indent, gap: if i == 0 { gap } else { 0.0 }, beside: false, parts, rule: None });
        }
    };
    add(&mut lines, 22.0, true, 0.0, 0.0, title.to_string());
    for (b, (depth, n)) in blocks.iter().zip(crate::pages_md::outline(blocks)) {
        if b["type"] == "table" {
            lines.extend(table(b, with));
            if b["text"].as_str().is_none_or(str::is_empty) { continue; }
        }
        let (kind, text) = (b["type"].as_str().unwrap_or("text"), b["text"].as_str().unwrap_or_default());
        if let Some(p) = picture(b, depth, with) { lines.push(p); if kind != "preview" { if let Some(c) = crate::pages_md::caption(b) { add(&mut lines, 9.0, false, 14.0 * depth as f32, 2.0, c.into()); } continue; } }
        let add = |lines: &mut Vec<Line>, size, bold, indent: f32, gap, text| add(lines, size, bold, indent + 14.0 * depth as f32, gap, text);
        match kind {
            "h1" => add(&mut lines, 18.0, true, 0.0, 10.0, text.into()),
            "h2" => add(&mut lines, 15.0, true, 0.0, 8.0, text.into()),
            "h3" => add(&mut lines, 13.0, true, 0.0, 6.0, text.into()),
            "toggle" => add(&mut lines, 11.0, false, 0.0, 4.0, format!("- {text}")),
            "bullet" => add(&mut lines, 11.0, false, 14.0, 2.0, format!("\u{2022} {text}")),
            "number" => add(&mut lines, 11.0, false, 14.0, 2.0, format!("{n}. {text}")),
            "todo" => add(&mut lines, 11.0, false, 14.0, 2.0, format!("[{}] {text}", if b["checked"].as_bool().unwrap_or(false) { "x" } else { " " })),
            "quote" => add(&mut lines, 11.0, false, 18.0, 4.0, text.into()),
            "code" => add(&mut lines, 10.0, false, 14.0, 4.0, text.into()),
            "callout" => add(&mut lines, 11.0, false, 14.0, 4.0, text.into()),
            "path" => if !text.is_empty() { add(&mut lines, 11.0, false, 0.0, 5.0, text.into()) },
            "toc" => {
                for (d, t) in crate::pages_md::headings(blocks) { add(&mut lines, 11.0, false, 14.0 * d as f32, 2.0, t); }
                if !text.is_empty() { add(&mut lines, 11.0, false, 0.0, 5.0, text.into()); }
            }
            "divider" => lines.push(Line { size: 11.0, rule: Some(Rule::Across), ..Line::default() }),
            "file" => add(&mut lines, 11.0, false, 0.0, 4.0, format!("File: {}", b["name"].as_str().unwrap_or_default())),
            "photo" => add(&mut lines, 11.0, false, 0.0, 4.0, crate::pages_md::PHOTO.into()),
            _ => add(&mut lines, 11.0, false, 0.0, 5.0, text.into()),
        }
    }
    lines
}

/// What the window is to draw for this document: each sign, and whether it is bold
pub fn signs(title: &str, blocks: &[Value], own: &[(String, String)]) -> Vec<(String, bool)> {
    let with = With { own, signs: &Signs::default() };
    let mut out = std::collections::BTreeSet::new();
    for l in lines(title, blocks, &with) {
        for p in &l.parts { if let Part::Sign(s) = p { out.insert((with.named(s).0.to_string(), l.bold)); } }
    }
    out.into_iter().take(MAX_SIGNS).collect()
}

/// The title and blocks (`{type, text, checked?}`) as the bytes of a PDF
pub fn export_pdf(title: &str, blocks: &[Value], with: &With) -> Vec<u8> {
    // lines onto pages
    let mut pages: Vec<Vec<u8>> = vec![];
    let mut cur: Vec<u8> = vec![];
    let mut y = H - MARGIN;
    // what is still to come under a table's row, and the columns of one that goes on
    let (mut under, mut open) = (0.0, None);
    let stroke = |cur: &mut Vec<u8>, x: f32, y: f32, to: (f32, f32)| cur.extend_from_slice(format!("q 0.75 G 0.5 w {x:.2} {y:.2} m {:.2} {:.2} l S Q\n", to.0, to.1).as_bytes());
    let down = |cur: &mut Vec<u8>, columns: usize, top: f32, low: f32| for i in 0..=columns {
        let x = MARGIN + (W - 2.0 * MARGIN) / columns as f32 * i as f32;
        stroke(cur, x, top, (x, low));
    };
    for Line { size, bold, indent, gap, beside, parts, rule } in lines(title, blocks, with) {
        let lead = match rule { _ if beside => 0.0, Some(Rule::Picture { high, .. }) => high + CLEAR, _ => size * LEAD };
        if !beside { y -= std::mem::take(&mut under); }
        let end = if let Some(Rule::Row { last: true, .. }) = rule { UNDER } else { 0.0 };
        // a row stays whole where a page can hold it
        let whole = match rule { Some(Rule::Row { high, .. }) if high <= H - 2.0 * MARGIN => high, _ => 0.0 };
        let mut top = H - MARGIN;
        if lead > 0.0 && y - gap - (lead + end.max(REST)).max(whole) < MARGIN && !cur.is_empty() {
            // (a row that goes on is closed here, under its words)
            if let Some(columns) = open {
                stroke(&mut cur, MARGIN, y - REST, (W - MARGIN, y - REST));
                down(&mut cur, columns, y, y - REST);
            }
            if pages.len() + 1 >= MAX_PAGES { break; }
            pages.push(std::mem::take(&mut cur));
            y = top;
        } else {
            top = y - gap;
            y = top;
        }
        y -= lead;
        match rule {
            Some(Rule::Across) => stroke(&mut cur, MARGIN, y + 4.0, (W - MARGIN, y + 4.0)),
            Some(Rule::Row { columns, last, head, .. }) => {
                let low = y - end;
                if head { cur.extend_from_slice(format!("q 0.95 g {MARGIN:.2} {low:.2} {:.2} {:.2} re f Q\n", W - 2.0 * MARGIN, top - low).as_bytes()); }
                if gap > 0.0 || top == H - MARGIN { stroke(&mut cur, MARGIN, top, (W - MARGIN, top)); }
                if last { stroke(&mut cur, MARGIN, low, (W - MARGIN, low)); }
                down(&mut cur, columns, top, low);
                (under, open) = (end, (!last).then_some(columns));
            }
            Some(Rule::Picture { at, wide, high }) => cur.extend_from_slice(format!("q {wide:.2} 0 0 {high:.2} {:.2} {:.2} cm /P{at} Do Q\n", MARGIN + indent, y + CLEAR).as_bytes()),
            None => {}
        }
        let mut x = MARGIN + indent;
        // (one that was not drawn is words like those beside it)
        let mut seen = vec![];
        for p in parts {
            add(&mut seen, match p { Part::Sign(s) if with.sign(&s, bold).is_none() => Part::Words(with.named(&s).1.to_string()), p => p });
        }
        for p in &seen {
            let wide = with.wide(p, size, bold);
            let drawn = match p { Part::Sign(s) => with.sign(s, bold), Part::Words(_) => None };
            match (p, drawn) {
                (Part::Sign(s), Some(Sign { at, .. })) => {
                    // (a space that is not seen: readers put the words in the place of letters)
                    let said: String = with.named(s).1.encode_utf16().map(|u| format!("{u:04X}")).collect();
                    cur.extend_from_slice(format!("/Span << /ActualText <FEFF{said}> >> BDC q BT 3 Tr /F1 {size} Tf {x:.2} {y:.1} Td ( ) Tj ET Q q {wide:.2} 0 0 {:.2} {x:.2} {:.2} cm /S{at} Do Q EMC\n", size * TALL, y - size * UP).as_bytes());
                }
                (Part::Words(t) | Part::Sign(t), _) => {
                    cur.extend_from_slice(format!("BT /{} {size} Tf {x:.2} {y:.1} Td (", if bold { "F2" } else { "F1" }).as_bytes());
                    cur.extend(escape(t));
                    cur.extend_from_slice(b") Tj ET\n");
                }
            }
            x += wide;
        }
    }
    pages.push(cur);
    // the objects: 1 catalog, 2 pages, 3 and 4 the fonts, the pictures' names
    // and the pictures if there are any, then a page and its content each
    let mut drawn: Vec<(char, &Sign)> = with.signs.0.values().map(|s| ('S', s)).chain(with.signs.1.values().map(|s| ('P', s))).collect();
    drawn.sort_by_key(|(kind, s)| (*kind, s.at));
    let first = if drawn.is_empty() { 5 } else { 6 + drawn.len() };
    let mut objs: Vec<Vec<u8>> = vec![];
    let kids: String = (0..pages.len()).map(|i| format!("{} 0 R ", first + 2 * i)).collect();
    objs.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    objs.push(format!("<< /Type /Pages /Kids [ {kids}] /Count {} >>", pages.len()).into_bytes());
    objs.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec());
    objs.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_vec());
    let stream = |head: String, bytes: &[u8]| {
        let mut s = format!("<< {head}/Length {} >>\nstream\n", bytes.len()).into_bytes();
        s.extend_from_slice(bytes);
        s.extend_from_slice(b"\nendstream");
        s
    };
    if !drawn.is_empty() {
        let names: String = drawn.iter().enumerate().map(|(i, (kind, s))| format!("/{kind}{} {} 0 R ", s.at, 6 + i)).collect();
        objs.push(format!("<< {names}>>").into_bytes());
        for (_, d) in &drawn {
            objs.push(stream(format!("/Type /XObject /Subtype /Image /Width {} /Height {} /BitsPerComponent 8 /ColorSpace /{} /Filter /DCTDecode ", d.w, d.h, if d.grey { "DeviceGray" } else { "DeviceRGB" }), &d.jpeg));
        }
    }
    let pictures = if drawn.is_empty() { "" } else { " /XObject 5 0 R" };
    for (i, content) in pages.iter().enumerate() {
        objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {W} {H}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >>{pictures} >> /Contents {} 0 R >>", first + 1 + 2 * i).into_bytes());
        objs.push(stream(String::new(), content));
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut at = vec![];
    for (i, o) in objs.iter().enumerate() {
        at.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for a in at { out.extend_from_slice(format!("{a:010} 00000 n \n").as_bytes()); }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn export_pdf(title: &str, blocks: &[Value]) -> Vec<u8> { super::export_pdf(title, blocks, &With { own: &[], signs: &Signs::default() }) }

    fn text(bytes: &[u8]) -> String { bytes.iter().map(|b| *b as char).collect() }

    #[test]
    fn a_pdf_has_its_parts_and_its_offsets_are_true() {
        let pdf = export_pdf("Reno plan", &[json!({ "type": "h1", "text": "Tiles" }), json!({ "type": "bullet", "text": "buy grout" }),
            json!({ "type": "todo", "text": "paint", "checked": true }), json!({ "type": "text", "text": "plain words" })]);
        let t = text(&pdf);
        assert!(t.starts_with("%PDF-1.4\n") && t.ends_with("%%EOF\n"));
        for s in ["/Type /Catalog", "/Helvetica-Bold", "(Reno plan) Tj", "(Tiles) Tj", "[x] paint", "plain words"] { assert!(t.contains(s), "{s}"); }
        // startxref names the xref table, and each entry the start of its object (offsets are bytes)
        let tail = t.rsplit("startxref\n").next().unwrap();
        let start: usize = tail.lines().next().unwrap().parse().unwrap();
        assert!(pdf[start..].starts_with(b"xref\n"));
        let table = text(&pdf[start..]);
        let entries: Vec<&str> = table.lines().skip(3).take_while(|l| l.ends_with(" n ")).collect();
        assert_eq!(entries.len(), 4 + 2);
        for (i, e) in entries.iter().enumerate() {
            let off: usize = e[..10].parse().unwrap();
            assert!(pdf[off..].starts_with(format!("{} 0 obj", i + 1).as_bytes()), "object {}", i + 1);
        }
    }

    #[test]
    fn text_cannot_break_out_of_its_string() {
        let pdf = export_pdf("t", &[json!({ "type": "text", "text": r") Tj ET /Evil (x \ (y) é 日本" })]);
        let t = text(&pdf);
        assert!(t.contains(r"(\) Tj ET /Evil \(x \\ \(y\) \xe9 ??) Tj ET") || t.contains(r"\) Tj ET /Evil \(x \\ \(y\)"), "parens and backslashes are escaped: {t}");
        assert!(!t.contains('日') && t.contains("??"), "outside Latin-1 becomes ?");
        // an unescaped paren would end the string: every one in the content stream has a backslash before it
        let body = t.split("stream\n").nth(1).unwrap();
        let line = body.lines().find(|l| l.contains("Evil")).unwrap();
        let inner = &line[line.find('(').unwrap() + 1..line.rfind(") Tj ET").unwrap()];
        let mut open = 0i32;
        let mut esc = false;
        for c in inner.chars() {
            if esc { esc = false; continue; }
            match c { '\\' => esc = true, '(' | ')' => open += 1, _ => {} }
        }
        assert_eq!(open, 0, "no bare parenthesis in the string: {inner}");
    }

    #[test]
    fn long_text_wraps_and_runs_onto_more_pages() {
        let words = "word ".repeat(6000);
        let pdf = export_pdf("long", &[json!({ "type": "text", "text": words }), json!({ "type": "text", "text": "x".repeat(900) })]);
        let t = text(&pdf);
        let pages = t.matches("/Type /Page ").count();
        assert!((3..=MAX_PAGES).contains(&pages), "{pages}");
        assert!(t.contains(&format!("/Count {pages}")));
        // nothing runs off the page: no line holds more than a line's worth
        let longest = t.lines().filter(|l| l.contains(") Tj ET")).map(|l| l.len()).max().unwrap();
        assert!(longest < 200, "{longest}");
        let with = With { own: &[], signs: &Signs::default() };
        let wrap = |t: &str| with.wrap(t, 11.0, false, 100.0);
        assert!(wrap("a b c").len() == 1 && wrap(&"z".repeat(500)).len() > 5);
        for t in ["WWW MMM ".repeat(40), "z".repeat(500), "ill ".repeat(90)] {
            for l in wrap(&t) { assert!(l.iter().map(|p| with.wide(p, 11.0, false)).sum::<f32>() <= 100.0 + 3.1, "{l:?}"); }
        }
    }

    #[test]
    fn a_table_has_its_lines_on_every_page() {
        let table = |rows: usize, cols: usize, words: &str| json!({ "type": "table", "table": { "header": true, "rows": (0..rows).map(|_| json!({ "cells": vec![json!({ "text": words }); cols] })).collect::<Vec<_>>() } });
        // each page's strokes: those across, and those down as (from, to)
        type Drawn = (Vec<f32>, Vec<(f32, f32)>, Vec<f32>);
        let strokes = |b: Value| -> Vec<Drawn> {
            let pdf = export_pdf("T", &[b]);
            text(&pdf).split("stream\n").skip(1).step_by(2).map(|s| {
                let (mut across, mut down, mut words) = (vec![], vec![], vec![]);
                for l in s.lines() {
                    let n: Vec<f32> = l.split(' ').filter_map(|x| x.parse().ok()).collect();
                    if l.ends_with("l S Q") { let n = &n[2..]; if n[1] == n[3] { across.push(n[1]); } else { assert_eq!(n[0], n[2]); down.push((n[1], n[3])); } }
                    if l.starts_with("BT /F1 10") || l.starts_with("BT /F1 8") { words.push(n[2]); }
                }
                (across, down, words)
            }).collect()
        };
        let one = strokes(table(2, 3, "a"));
        assert_eq!((one.len(), one[0].0.len(), one[0].1.len()), (1, 3, 8), "a line above, between and under; four down each row");
        assert!(one[0].0[2] < one[0].2[0], "the last is under the words");
        for (rows, cols, words) in [(120, 3, "a".to_string()), (3, 2, "long ".repeat(400)), (2, 2, "long ".repeat(4000)), (40, 9, "many columns".into()), (40, 14, "more".into())] {
            for (across, down, words) in strokes(table(rows, cols, &words)) {
                let (top, low) = (across.iter().copied().fold(0.0, f32::max), across.iter().copied().fold(H, f32::min));
                assert!(low >= MARGIN - 0.01 && top <= H - MARGIN + 0.01, "{low} {top}");
                assert!(down.iter().all(|(a, b)| *a <= top && *b >= low), "what goes down ends at a line across");
                assert!(words.iter().all(|y| *y < top && *y > low), "the words are in the box");
            }
        }
        let rule = text(&export_pdf("T", &[json!({ "type": "divider" })]));
        assert!(rule.matches("l S Q").count() == 1 && !rule.contains("(--"));
    }

    #[test]
    fn an_empty_page_is_still_a_pdf() {
        let t = text(&export_pdf("", &[]));
        assert!(t.contains("/Count 1") && t.ends_with("%%EOF\n"));
    }

    fn seen(t: &str) -> Vec<String> { parts(t).into_iter().map(|p| match p { Part::Words(w) => format!("w{w}"), Part::Sign(s) => format!("s{s}") }).collect() }

    #[test]
    fn what_helvetica_lacks_is_drawn_sign_by_sign() {
        assert_eq!(seen("Trip 🎉🎉 to Köln"), ["wTrip ", "s🎉", "s🎉", "w to Köln"]);
        // one sign of several characters: a family, a skin, a flag, a key, a look
        assert_eq!(seen("👩‍👩‍👧👍🏽🇩🇪🇫🇷1️⃣❤️!"), ["s👩‍👩‍👧", "s👍🏽", "s🇩🇪", "s🇫🇷", "s1️⃣", "s❤️", "w!"]);
        // other scripts: word by word, or sign by sign where nothing stands between words
        assert_eq!(seen("the Привет, Łódź 日本"), ["wthe ", "sПривет,", "w ", "sŁódź", "w ", "s日", "s本"]);
        let long = "ж".repeat(60);
        assert_eq!(parts(&long).iter().map(|p| match p { Part::Sign(s) => s.chars().count(), _ => 0 }).collect::<Vec<_>>(), [24, 24, 12]);
        assert!(seen("").is_empty() && seen("\u{fe0f}") == ["s\u{fe0f}"]);
    }

    // the smallest file with the header that is read: 30 wide, 13 high
    fn jpeg() -> Vec<u8> { [&[0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xc0, 0, 11, 8, 0, 13, 0, 30, 3][..], &[0; 6], &[0xff, 0xd9]].concat() }

    #[test]
    fn a_drawn_sign_stands_in_its_line_and_is_read_out() {
        let own = [("p/cat.png".to_string(), ":cat:".to_string())];
        let blocks = [json!({ "type": "text", "text": "go 🎉 now \u{F0000}" }), json!({ "type": "table", "table": { "header": true, "rows": [{ "cells": [{ "text": "🎉" }] }] } })];
        assert_eq!(signs("T 🧱", &blocks, &own), [("p/cat.png".to_string(), false), ("🎉".to_string(), false), ("🎉".to_string(), true), ("🧱".to_string(), true)]);
        let mut drawn = Signs::default();
        for (s, bold) in signs("T 🧱", &blocks, &own) { drawn.put(&s, bold, jpeg()); }
        let t = text(&super::export_pdf("T 🧱", &blocks, &With { own: &own, signs: &drawn }));
        assert_eq!(t.matches("/Subtype /Image /Width 30 /Height 13").count(), 4);
        assert_eq!(t.matches(" Do Q EMC").count(), 4);
        // "go " is 556 + 556 + 278 thousandths of 11 wide, the picture 30/13 of its height
        assert!(t.contains("(go ) Tj ET\n/Span << /ActualText <FEFFD83CDF89> >> BDC q BT 3 Tr /F1 11 Tf 71.29 "), "{t}");
        assert!(t.contains("q 33.00 0 0 14.30 71.29 ") && t.contains("BT /F1 11 Tf 104.29 "), "the words go on behind it: {t}");
        assert!(t.contains("<FEFF003A006300610074003A>") && !t.contains('?'));
        // without its picture: a mark, and one's own by its name
        let t = text(&super::export_pdf("T 🧱", &blocks, &With { own: &own, signs: &Signs::default() }));
        assert!(t.contains("(T ?) Tj") && t.contains("(go ? now :cat:) Tj") && !t.contains("/Image"), "{t}");
    }

    #[test]
    fn only_a_picture_is_put_in() {
        let mut s = Signs::default();
        for bad in [vec![], b"%PDF".to_vec(), jpeg()[..12].to_vec(), [jpeg(), b"endstream".to_vec()].concat(), vec![0xff, 0xd8, 0xff, 0xe0, 0, 0, 0xff, 0xd9], [jpeg()[..16].to_vec(), vec![0xff, 0xd9]].concat()] { s.put("x", false, bad); }
        let mut flat = jpeg();
        flat[14] = 0;
        s.put("x", false, flat);
        assert!(s.0.is_empty());
        s.put("x", false, jpeg());
        assert_eq!(s.0.len(), 1);
    }
}
