//! What a file given to a chat says (docs/design/ai.md, Files in a chat): the
//! words of a PDF, a Word or an Excel file, or a text of any kind, read on
//! this device. The file is another's, so nothing in it is trusted: no part
//! is unpacked past a limit, no entity or address in it is followed, and only
//! its words leave here.
use commonty_app_device::device::Device;
use commonty_pdf::{Cancel, Document, Error, Limits};
use quick_xml::events::{BytesStart, Event};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::PathBuf;
use std::time::Instant;

/// The largest file read
pub const MOST_FILE: usize = 32 * 1024 * 1024;
/// One part of a Word or Excel file, unpacked
const MOST_PART: u64 = 64 * 1024 * 1024;
/// Characters kept of one file: some 100,000 tokens
pub const MOST_WORDS: usize = 400_000;
/// A PDF's pages are read for this long
const MOST_MS: u64 = 20_000;
/// Pages of a scan that go as pictures, and dots of their longer side: more is made smaller by who looks at them
const MOST_PAGES: usize = 10;
const PAGE_DOTS: f64 = 1568.0;
/// Columns of a sheet
const MOST_COLUMNS: usize = 256;

/// Text as it is found, up to `MOST_WORDS`
#[derive(Default)]
struct Words {
    text: String,
    chars: usize,
    cut: bool,
}

impl Words {
    /// false: it is full
    fn add(&mut self, s: &str) -> bool {
        for c in s.chars() {
            if self.chars == MOST_WORDS {
                self.cut = true;
                return false;
            }
            self.text.push(c);
            self.chars += 1;
        }
        true
    }
}

#[derive(Default)]
struct Dropped(std::collections::VecDeque<PathBuf>, Option<Instant>);

impl commonty_app_device::sitting::OfSitting for Dropped {
    const APP: &'static str = "ai";
}

/// Files dropped on the window, for the page to take while they are fresh: another app's page may have been meant
pub fn dropped(d: &Device, paths: Vec<PathBuf>) {
    if let Some(s) = d.this_sitting() {
        s.memory(|w: &mut Dropped| *w = Dropped(paths.into(), Some(Instant::now())));
    }
}

/// The next of them, with its bytes; null when there is none left
pub(crate) fn take(d: &Device) -> Result<Value, String> {
    let next = d.this_sitting().and_then(|s| {
        s.memory(|w: &mut Dropped| {
            let fresh = w.1.is_some_and(|at| at.elapsed().as_secs() < 60);
            w.1 = Some(Instant::now());
            if fresh { w.0.pop_front() } else { w.0.clear(); None }
        })
    });
    let Some(path) = next.flatten() else { return Ok(Value::Null) };
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let read = || -> Result<Vec<u8>, String> {
        let is = std::fs::metadata(&path).map_err(|e| e.to_string())?;
        if !is.is_file() {
            return Err("it is not a file".into());
        }
        if is.len() > MOST_FILE as u64 {
            return Err(format!("it is larger than {} MB", MOST_FILE / 1024 / 1024));
        }
        std::fs::read(&path).map_err(|e| e.to_string())
    };
    use base64::Engine;
    Ok(match read() {
        Ok(bytes) => json!({ "name": name, "data": base64::engine::general_purpose::STANDARD.encode(bytes) }),
        Err(e) => json!({ "name": name, "error": e }),
    })
}

const NO_WORDS: &str = "it has no text in it, only pictures of pages. A provider's model can look at them";

/// The words of `bytes`, and whether they were cut
pub fn words(bytes: &[u8]) -> Result<(String, bool), String> {
    if bytes.len() > MOST_FILE {
        return Err(format!("it is larger than {} MB", MOST_FILE / 1024 / 1024));
    }
    let mut w = Words::default();
    // a PDF may begin with a few other bytes
    if bytes[..bytes.len().min(1024)].windows(5).any(|b| b == b"%PDF-") {
        pdf(bytes, &mut w)?;
        if w.text.trim().is_empty() {
            return Err(NO_WORDS.into());
        }
    } else if bytes.starts_with(b"PK\x03\x04") {
        office(bytes, &mut w)?;
    } else if bytes.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) {
        return Err("it is in Office's old format, or has a password. Save it as .docx or .xlsx".into());
    } else {
        w.add(&plain(bytes).ok_or("this kind of file can't be read yet")?);
    }
    if w.text.trim().is_empty() {
        return Err("it is empty".into());
    }
    Ok((w.text.trim_end().to_string(), w.cut))
}

/// The file the page gives an action (`name`, and `data` in base64), read
pub fn read(action: &Value) -> Result<Value, String> {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let data = action["data"].as_str().filter(|d| d.len() <= MOST_FILE / 3 * 4 + 8).ok_or("the file is too large")?;
    let (name, bytes) = (action["name"].as_str().unwrap_or("File"), b64.decode(data).map_err(|_| "the file")?);
    match words(&bytes) {
        // asked only where the model that answers looks at pictures
        Err(e) if e == NO_WORDS && action["pictures"] == true => {
            let (pages, of) = scan(bytes).map_err(|e| format!("{name}: {e}"))?;
            Ok(json!({ "name": name, "pages": pages.iter().map(|p| b64.encode(p)).collect::<Vec<_>>(), "of": of }))
        }
        read => told(name, read),
    }
}

/// The first pages of a PDF as JPEG pictures, and how many it has
fn scan(bytes: Vec<u8>) -> Result<(Vec<Vec<u8>>, usize), String> {
    let stop = Cancel::new().within(MOST_MS);
    let odd = |e: Error| format!("it can't be read: {e}");
    let sizes: Vec<(f64, f64)> = Document::open(bytes.clone(), Limits::default(), &stop).and_then(|d| d.pages(&stop)).map_err(odd)?.iter().map(|p| p.size()).collect();
    let v = commonty_shared_pdf::Viewer::open(bytes, &stop).map_err(|e| e.to_string())?;
    let page = |(n, (w, h)): (usize, &(f64, f64))| v.as_picture(n, (PAGE_DOTS * 72.0 / w.max(*h).max(1.0)).clamp(36.0, 600.0), true, &stop).map_err(|e| e.to_string());
    Ok((sizes.iter().enumerate().take(MOST_PAGES).map(page).collect::<Result<_, _>>()?, sizes.len()))
}

/// An answer the person keeps, a file at the top of their Files: `name` as it
/// is given, with a number when there is one of that name. In storage once
/// this returns, and says its name
pub fn keep(d: &Device, action: &Value) -> Result<Value, String> {
    let text = action["text"].as_str().filter(|t| t.len() <= MOST_FILE).ok_or("the text is too long")?;
    let copy = d.read_copy()?;
    let had: std::collections::HashSet<String> = commonty_app_device::files::shown(&*copy).into_iter().map(|f| f.name.to_lowercase()).collect();
    let name = free(action["name"].as_str().unwrap_or(""), |n| had.contains(&n.to_lowercase()));
    // as an upload is stored: at the name's place, which may not be the name,
    // and never as a new version of a file that has it by then
    let at = d.place(&copy, &name)?;
    drop(copy);
    d.by("files").take_new_file(&at, &mut text.as_bytes())?;
    Ok(json!({ "name": name }))
}

// a name every system takes: a model or a person wrote it
pub fn free(name: &str, had: impl Fn(&str) -> bool) -> String {
    let (stem, end) = name.rsplit_once('.').unwrap_or((name, "txt"));
    let stem: String = stem.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { ' ' } else { c }).collect();
    let stem: String = stem.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
    let stem = match stem.trim_matches(['.', ' ']) { "" => "Answer", s => s };
    (1..).map(|n| if n == 1 { format!("{stem}.{end}") } else { format!("{stem} {n}.{end}") }).find(|n| !had(n)).unwrap_or_default()
}

pub fn view(name: &str, bytes: &[u8]) -> Result<Value, String> {
    told(name, words(bytes))
}

fn told(name: &str, read: Result<(String, bool), String>) -> Result<Value, String> {
    let (text, cut) = read.map_err(|e| format!("{name}: {e}"))?;
    Ok(json!({ "name": name, "text": text, "cut": cut }))
}

fn plain(b: &[u8]) -> Option<String> {
    let wide = |big: bool| {
        let u: Vec<u16> = b[2..].as_chunks().0.iter().map(|c| if big { u16::from_be_bytes(*c) } else { u16::from_le_bytes(*c) }).collect();
        String::from_utf16_lossy(&u)
    };
    if b.starts_with(&[0xff, 0xfe]) {
        return Some(wide(false));
    }
    if b.starts_with(&[0xfe, 0xff]) {
        return Some(wide(true));
    }
    let b = b.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(b);
    // no text has these
    if b.iter().any(|c| matches!(c, 0..=6 | 14..=26 | 28..=31)) {
        return None;
    }
    // older text files have a byte a letter
    Some(std::str::from_utf8(b).map_or_else(|_| b.iter().map(|c| *c as char).collect(), String::from))
}

fn pdf(bytes: &[u8], w: &mut Words) -> Result<(), String> {
    let stop = Cancel::new().within(MOST_MS);
    let odd = |e: Error| match e {
        Error::Encrypted => "it has a password".to_string(),
        e => format!("it can't be read: {e}"),
    };
    let doc = Document::open(bytes.to_vec(), Limits::default(), &stop).map_err(odd)?;
    let pages = doc.pages(&stop).map_err(odd)?;
    for (n, p) in pages.iter().enumerate() {
        if stop.stopped() {
            w.cut = true;
            break;
        }
        // a broken page does not take the others with it
        let Ok(t) = doc.page_text(p, &stop) else { continue };
        let t = t.plain();
        if !t.trim().is_empty() && !w.add(&format!("[Page {}]\n{}\n\n", n + 1, t.trim())) {
            break;
        }
    }
    Ok(())
}

type Zip<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

/// A part of the file; None: it has none of that name
fn part(z: &mut Zip, name: &str) -> Result<Option<Vec<u8>>, String> {
    let odd = |_| "it is damaged".to_string();
    let e = match z.by_name(name) {
        Ok(e) => e,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(_) => return Err("it is damaged, or has a password".into()),
    };
    let mut out = vec![];
    e.take(MOST_PART + 1).read_to_end(&mut out).map_err(odd)?;
    if out.len() as u64 > MOST_PART {
        return Err("it is too large when unpacked".into());
    }
    Ok(Some(out))
}

fn office(bytes: &[u8], w: &mut Words) -> Result<(), String> {
    let mut z = Zip::new(Cursor::new(bytes)).map_err(|_| "it is damaged")?;
    if let Some(doc) = part(&mut z, "word/document.xml")? {
        return word(&doc, w);
    }
    if let Some(book) = part(&mut z, "xl/workbook.xml")? {
        return excel(&mut z, &book, w);
    }
    Err("this kind of file can't be read yet".into())
}

enum Seen<'a> {
    /// its name without the prefix; the last says that it ends at once
    Start(&'a str, &'a BytesStart<'a>, bool),
    Text(&'a str),
    End(&'a str),
}

/// Goes through a part. `f` answers whether to go on
fn walk(xml: &[u8], f: &mut dyn FnMut(Seen) -> bool) -> Result<(), String> {
    let odd = |_| "it is damaged".to_string();
    let mut r = quick_xml::Reader::from_reader(xml);
    let mut buf = vec![];
    loop {
        buf.clear();
        let go = match r.read_event_into(&mut buf).map_err(odd)? {
            Event::Start(e) => f(Seen::Start(e.local_name().as_ref(), &e, false)),
            Event::Empty(e) => f(Seen::Start(e.local_name().as_ref(), &e, true)),
            Event::End(e) => f(Seen::End(e.local_name().as_ref())),
            Event::Text(t) => f(Seen::Text(&t.xml10_content())),
            Event::CData(t) => f(Seen::Text(&t)),
            Event::GeneralRef(g) => {
                let c = g.resolve_char_ref().ok().flatten().or(match &*g {
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "amp" => Some('&'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    // no other is defined, and none is looked up
                    _ => None,
                });
                c.is_none_or(|c| f(Seen::Text(c.encode_utf8(&mut [0; 4]))))
            }
            Event::Eof => return Ok(()),
            _ => true,
        };
        if !go {
            return Ok(());
        }
    }
}

fn attr(e: &BytesStart, name: &str) -> Option<String> {
    e.attributes().flatten().find(|a| a.key.local_name().as_ref() == name).and_then(|a| a.normalized_value(quick_xml::XmlVersion::Implicit1_0).ok().map(|v| v.to_string()))
}

fn word(xml: &[u8], w: &mut Words) -> Result<(), String> {
    let (mut on, mut cell, mut line) = (false, 0usize, String::new());
    walk(xml, &mut |s| {
        match s {
            Seen::Start("t", _, false) => on = true,
            Seen::End("t") => on = false,
            Seen::Text(t) if on => line.push_str(t),
            Seen::Start("tab", ..) if !line.is_empty() => line.push('\t'),
            Seen::Start("br" | "cr", ..) => line.push('\n'),
            Seen::Start("pStyle", e, _) => {
                let level = attr(e, "val").and_then(|v| v.strip_prefix("Heading").and_then(|n| n.parse::<usize>().ok()));
                if let Some(n) = level.filter(|n| (1..=6).contains(n)) {
                    line = format!("{} ", "#".repeat(n));
                }
            }
            Seen::Start("numPr", ..) if line.is_empty() => line.push_str("- "),
            Seen::Start("tc", _, false) => cell += 1,
            Seen::End("tc") => {
                cell = cell.saturating_sub(1);
                line.push_str(" | ");
            }
            // a table's row is a line
            Seen::End("p") if cell > 0 => line.push(' '),
            Seen::End("p" | "tr") => {
                line.push('\n');
                return w.add(&std::mem::take(&mut line));
            }
            _ => {}
        }
        true
    })
}

/// The column of "BC12", counted from 0
fn column(at: &str) -> Option<usize> {
    let n = at.bytes().take_while(u8::is_ascii_uppercase).take(4).fold(0usize, |n, b| n * 26 + usize::from(b - b'A') + 1);
    n.checked_sub(1)
}

/// The day of Excel's number, and its hour where it has one
fn date(n: f64, from_1904: bool) -> Option<String> {
    let n = if from_1904 { n + 1462.0 } else { n };
    if !(0.0..2_958_466.0).contains(&n) {
        return None;
    }
    let mins = ((n.fract() * 1440.0).round() as u32).min(1439);
    let hour = format!("{:02}:{:02}", mins / 60, mins % 60);
    if n < 1.0 {
        return Some(hour);
    }
    // it takes 1900 for a leap year, so days before its March are one off
    let days = n as i64 - if n >= 61.0 { 25_569 } else { 25_568 };
    // the civil day of a count from 1970 (Howard Hinnant's)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let day = format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + i64::from(m <= 2));
    Some(if mins > 0 { format!("{day} {hour}") } else { day })
}

/// Which of the cells' styles show a number as a date
fn dates(xml: &[u8]) -> Result<Vec<bool>, String> {
    let (mut own, mut out, mut on) = (HashMap::new(), vec![], false);
    walk(xml, &mut |s| {
        match s {
            Seen::Start("numFmt", e, _) => {
                if let (Some(id), Some(code)) = (attr(e, "numFmtId"), attr(e, "formatCode")) {
                    // what is quoted, in brackets or escaped is no sign of the format
                    let (mut plain, mut quoted, mut chars) = (String::new(), None, code.chars());
                    while let Some(c) = chars.next() {
                        match (quoted, c) {
                            (Some(q), c) if c == q => quoted = None,
                            (Some(_), _) => {}
                            (None, '"') => quoted = Some('"'),
                            (None, '[') => quoted = Some(']'),
                            (None, '\\') => drop(chars.next()),
                            (None, c) => plain.push(c.to_ascii_lowercase()),
                        }
                    }
                    own.insert(id, plain.contains(['y', 'd', 'h']) || plain.contains("mm"));
                }
            }
            Seen::Start("cellXfs", ..) => on = true,
            Seen::End("cellXfs") => on = false,
            Seen::Start("xf", e, _) if on => {
                let id = attr(e, "numFmtId").unwrap_or_default();
                out.push(own.get(&id).copied().unwrap_or_else(|| matches!(id.parse::<u32>(), Ok(14..=22 | 27..=36 | 45..=47 | 50..=58))));
            }
            _ => {}
        }
        true
    })?;
    Ok(out)
}

fn excel(z: &mut Zip, book: &[u8], w: &mut Words) -> Result<(), String> {
    let (mut sheets, mut old, mut paths, mut shared) = (vec![], false, HashMap::new(), vec![]);
    walk(book, &mut |s| {
        match s {
            Seen::Start("sheet", e, _) if sheets.len() < 200 => sheets.push((attr(e, "name").unwrap_or_default(), attr(e, "id").unwrap_or_default())),
            Seen::Start("workbookPr", e, _) => old = attr(e, "date1904").is_some_and(|v| v == "1" || v == "true"),
            _ => {}
        }
        true
    })?;
    walk(&part(z, "xl/_rels/workbook.xml.rels")?.unwrap_or_default(), &mut |s| {
        if let Seen::Start("Relationship", e, _) = s {
            if let (Some(id), Some(to)) = (attr(e, "Id"), attr(e, "Target")) {
                paths.insert(id, to.strip_prefix('/').map_or_else(|| format!("xl/{to}"), String::from));
            }
        }
        true
    })?;
    if let Some(all) = part(z, "xl/sharedStrings.xml")? {
        let (mut on, mut aside) = (false, false);
        walk(&all, &mut |s| {
            match s {
                Seen::Start("si", ..) => shared.push(String::new()),
                // how a word is spoken
                Seen::Start("rPh", _, false) => aside = true,
                Seen::End("rPh") => aside = false,
                Seen::Start("t", _, false) => on = !aside,
                Seen::End("t") => on = false,
                Seen::Text(t) if on => shared.iter_mut().last().into_iter().for_each(|s| s.push_str(t)),
                _ => {}
            }
            true
        })?;
    }
    let dates = part(z, "xl/styles.xml")?.map(|s| dates(&s)).transpose()?.unwrap_or_default();
    for (name, id) in sheets {
        let Some(sheet) = paths.get(&id).map(|p| part(z, p)).transpose()?.flatten() else { continue };
        if !w.add(&format!("[Sheet {name}]\n")) {
            return Ok(());
        }
        let (mut row, mut kind, mut dated, mut col, mut on, mut value) = (Vec::<String>::new(), String::new(), false, 0, false, String::new());
        walk(&sheet, &mut |s| {
            match s {
                Seen::Start("row", ..) => row.clear(),
                Seen::Start("c", e, _) => {
                    col = attr(e, "r").and_then(|r| column(&r)).unwrap_or(row.len());
                    kind = attr(e, "t").unwrap_or_default();
                    dated = attr(e, "s").and_then(|s| s.parse::<usize>().ok()).and_then(|s| dates.get(s).copied()).unwrap_or(false);
                    value.clear();
                }
                Seen::Start("v" | "t", _, false) => on = true,
                Seen::End("v" | "t") => on = false,
                Seen::Text(t) if on => value.push_str(t),
                Seen::End("c") if !value.is_empty() && col < MOST_COLUMNS => {
                    let said = match kind.as_str() {
                        "s" => value.trim().parse::<usize>().ok().and_then(|i| shared.get(i).cloned()).unwrap_or_default(),
                        "b" => if value == "1" { "TRUE".into() } else { "FALSE".into() },
                        "" | "n" if dated => value.parse().ok().and_then(|n| date(n, old)).unwrap_or_else(|| value.clone()),
                        // as Excel shows it: 0.1 and not 0.10000000000000001
                        "" | "n" => value.parse::<f64>().ok().filter(|_| value.len() > 15).and_then(|n| format!("{n:.14e}").parse::<f64>().ok()).map_or_else(|| value.clone(), |n| n.to_string()),
                        _ => value.clone(),
                    };
                    if row.len() <= col {
                        row.resize(col + 1, String::new());
                    }
                    row[col] = said.replace(['\t', '\n', '\r'], " ");
                }
                Seen::End("row") if !row.is_empty() => return w.add(&(row.join("\t") + "\n")),
                _ => {}
            }
            true
        })?;
        w.add("\n");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_kept_answer_has_a_name_every_system_takes() {
        let none = |_: &str| false;
        assert_eq!(free("A plan: Tue/Wed?.md", none), "A plan Tue Wed.md");
        assert_eq!(free("../../.bashrc.md", none), "bashrc.md");
        assert_eq!(free(" . .md", none), "Answer.md");
        assert_eq!(free(&format!("{}.py", "x".repeat(300)), none).len(), 83);
        assert_eq!(free("Plan.md", |n| ["Plan.md", "Plan 2.md"].contains(&n)), "Plan 3.md");
    }

    fn zipped(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        for (n, t) in parts {
            z.start_file(*n, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
            z.write_all(t.as_bytes()).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    fn said(b: &[u8]) -> String {
        words(b).unwrap().0
    }

    #[test]
    fn a_word_file_says_its_headings_lists_and_tables() {
        let doc = r#"<w:document xmlns:w="w"><w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Rent &amp; repairs</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">The rent is </w:t></w:r><w:r><w:t>&#8364;900.</w:t></w:r><w:r><w:delText>gone</w:delText></w:r></w:p>
<w:p><w:pPr><w:numPr/></w:pPr><w:r><w:t>Keys</w:t></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>Room</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Size</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
</w:body></w:document>"#;
        assert_eq!(said(&zipped(&[("word/document.xml", doc)])), "# Rent & repairs\nThe rent is €900.\n- Keys\nRoom  | Size  |");
    }

    #[test]
    fn an_excel_file_says_its_sheets_with_dates_as_dates() {
        let x = |sheet: &str| zipped(&[
            ("xl/workbook.xml", r#"<workbook xmlns:r="r"><sheets><sheet name="Costs" sheetId="1" r:id="rId1"/></sheets></workbook>"#),
            ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#),
            ("xl/sharedStrings.xml", "<sst><si><t>Day</t></si><si><r><t>Pa</t></r><r><t>id</t></r><rPh><t>no</t></rPh></si></sst>"),
            ("xl/styles.xml", r#"<styleSheet><numFmts><numFmt numFmtId="164" formatCode="dd\.mm\.yyyy"/><numFmt numFmtId="165" formatCode="0.00 &quot;days&quot;"/></numFmts><cellStyleXfs><xf numFmtId="14"/></cellStyleXfs><cellXfs><xf numFmtId="0"/><xf numFmtId="164"/><xf numFmtId="165"/><xf numFmtId="22"/></cellXfs></styleSheet>"#),
            ("xl/worksheets/sheet1.xml", sheet),
        ]);
        let sheet = r#"<worksheet><sheetData><row><c r="A1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c></row>
<row><c r="A2" s="1"><v>46024</v></c><c r="B2"><f>1+1</f><v>0.10000000000000001</v></c><c r="C2" s="2"><v>5</v></c><c r="D2" t="b"><v>1</v></c><c r="E2" s="3"><v>46024.5</v></c><c r="F2" t="inlineStr"><is><t>x</t></is></c></row></sheetData></worksheet>"#;
        assert_eq!(said(&x(sheet)), "[Sheet Costs]\nDay\t\tPaid\n2026-01-02\t0.1\t5\tTRUE\t2026-01-02 12:00\tx");
        assert_eq!((date(1.0, false).unwrap(), date(60_000.0, false).unwrap(), date(0.75, false).unwrap(), date(0.0, true).unwrap()), ("1900-01-01".into(), "2064-04-08".into(), "18:00".into(), "1904-01-01".into()));
        // a cell that says it is far to the right makes no row that long
        assert_eq!(said(&x(r#"<worksheet><row><c r="ZZZZ1"><v>1</v></c><c r="A1"><v>2</v></c></row></worksheet>"#)), "[Sheet Costs]\n2");
    }

    #[test]
    fn text_is_read_whatever_it_is_written_in_and_what_is_none_is_said() {
        assert_eq!(said("fn main() {}\n".as_bytes()), "fn main() {}");
        assert_eq!(said(b"\xef\xbb\xbfcaf\xc3\xa9"), "café");
        assert_eq!(said(b"caf\xe9"), "café");
        assert_eq!(said(b"\xff\xfeh\0i\0"), "hi");
        for (b, why) in [(&b"\x7fELF\x02\x01\x01\0\0"[..], "can't be read yet"), (b" \n", "empty"), (b"\xd0\xcf\x11\xe0rest", "old format"), (b"PK\x03\x04rubbish", "damaged"), (b"%PDF-1.7 rubbish", "can't be read")] {
            let e = words(b).unwrap_err();
            assert!(e.contains(why), "{e}");
        }
        assert!(words(&zipped(&[("a.txt", "x")])).unwrap_err().contains("can't be read yet"));
        assert_eq!(view("a.bin", b"\0").unwrap_err(), "a.bin: this kind of file can't be read yet");
    }

    #[test]
    fn a_bomb_and_a_long_text_end_at_their_limits() {
        let long = "word ".repeat(MOST_WORDS / 5 + 10);
        let (text, cut) = words(long.as_bytes()).unwrap();
        assert!(cut && text.chars().count() <= MOST_WORDS);
        let doc = "<w:t>a</w:t>".repeat(MOST_PART as usize / 12 + 10);
        assert!(words(&zipped(&[("word/document.xml", &doc)])).unwrap_err().contains("too large"));
        // an entity of its own is not looked up
        let own = r#"<!DOCTYPE x [<!ENTITY a SYSTEM "file:///etc/passwd">]><w:p><w:t>one &a;two</w:t></w:p>"#;
        assert_eq!(said(&zipped(&[("word/document.xml", own)])), "one two");
    }

    fn a_pdf(text: &str) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut at = vec![];
        for (i, o) in [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".into(),
            format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        ]
        .iter()
        .enumerate()
        {
            at.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(b"xref\n0 6\n0000000000 65535 f \n");
        at.iter().for_each(|a| out.extend(format!("{a:010} 00000 n \n").bytes()));
        out.extend(format!("trailer << /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF").bytes());
        out
    }

    #[test]
    fn a_pdf_says_its_pages_and_one_of_pictures_shows_them_only_where_asked() {
        use base64::Engine;
        assert_eq!(said(&a_pdf("BT /F1 12 Tf 72 700 Td (The rent is 900) Tj ET")), "[Page 1]\nThe rent is 900");
        let data = base64::engine::general_purpose::STANDARD.encode(a_pdf("0 0 1 rg 100 100 300 300 re f"));
        let ask = |pictures: bool| read(&json!({ "name": "scan.pdf", "data": data, "pictures": pictures }));
        assert!(ask(false).unwrap_err().starts_with("scan.pdf: it has no text in it"));
        let r = ask(true).unwrap();
        assert_eq!((r["of"].as_u64(), r["pages"].as_array().unwrap().len()), (Some(1), 1));
        let page = base64::engine::general_purpose::STANDARD.decode(r["pages"][0].as_str().unwrap()).unwrap();
        assert!(page.starts_with(&[0xff, 0xd8, 0xff]) && page.len() < 200_000, "{}", page.len());
    }
}
