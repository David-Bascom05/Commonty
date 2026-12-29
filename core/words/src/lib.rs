//! The words in a file, for a search on the device (docs/design/search.md):
//! `read` gives a file's text line by line, `find` the line a search is
//! after. No network, no other file, nothing run; a file that is damaged or
//! past a limit gives what was read of it, and says that is not all.
#![forbid(unsafe_code)]
mod book;
mod doc;
mod find;
mod zip;

pub use find::{find, Found, Query};

/// Begins a line that says which page or sheet follows, and a table's row
/// before its cells: characters no file's own text keeps (`push`)
pub(crate) const PART: char = '\u{c}';
pub(crate) const ROW: char = '\u{e}';
pub(crate) const CELLS: char = '\u{f}';

/// What can be read of a file, by its name
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Pdf,
    Word,
    Excel,
    OpenText,
    OpenSheets,
}

const TEXT: &str = "txt log ini conf md markdown csv tsv js mjs ts rs py nix sh toml yaml yml json c h cpp hpp go java rb lua lean css html sql fg";

pub fn kind(name: &str) -> Option<Kind> {
    let end = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match end.as_str() {
        "pdf" => Kind::Pdf,
        "docx" | "docm" => Kind::Word,
        "xlsx" | "xlsm" => Kind::Excel,
        "odt" => Kind::OpenText,
        "ods" => Kind::OpenSheets,
        e if TEXT.split(' ').any(|t| t == e) => Kind::Text,
        _ => return None,
    })
}

/// A file's text, and whether that is all of it
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text {
    pub text: String,
    pub whole: bool,
}

/// The text of a file, `most` bytes of it. `on` is asked again and again:
/// once it says no, what was read so far is given
pub fn read(kind: Kind, bytes: &[u8], most: usize, on: &dyn Fn() -> bool) -> Text {
    let mut out = Out { text: String::new(), most, whole: true, on };
    let done = match kind {
        Kind::Text => {
            out.push(&plain(bytes));
            Some(())
        }
        Kind::Pdf => pdf(bytes, &mut out),
        Kind::Word => doc::word(bytes, &mut out),
        Kind::OpenText => doc::open(bytes, &mut out),
        Kind::Excel => book::excel(bytes, &mut out),
        Kind::OpenSheets => book::open(bytes, &mut out),
    };
    Text { whole: out.whole && done.is_some(), text: out.text }
}

/// A text of `read` as a person would write it: a page and a sheet by their
/// names, a row's cells after its number
pub fn written(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split('\n') {
        if let Some(part) = line.strip_prefix(PART) {
            let (page, name) = (part.starts_with('p'), part.get(1..).unwrap_or_default());
            out.push_str(if page { "Page " } else { "Sheet " });
            out.push_str(name);
        } else if let Some((row, cells)) = line.strip_prefix(ROW).and_then(|l| l.split_once(CELLS)) {
            out.push_str("Row ");
            out.push_str(row);
            out.push_str(": ");
            out.push_str(cells);
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// What is read, as far as it may grow
pub(crate) struct Out<'a> {
    text: String,
    most: usize,
    whole: bool,
    on: &'a dyn Fn() -> bool,
}

impl Out<'_> {
    /// Whether there is room, and somebody still wants it
    pub(crate) fn more(&mut self) -> bool {
        self.whole = self.whole && self.text.len() < self.most && (self.on)();
        self.whole
    }

    /// A part could not be read, the rest can
    pub(crate) fn missed(&mut self) {
        self.whole = false;
    }

    /// A file's own text: of its control characters only the end of a line
    /// and a tab stay
    pub(crate) fn push(&mut self, s: &str) {
        for c in s.chars() {
            if self.text.len() + c.len_utf8() > self.most {
                self.whole = false;
                return;
            }
            if !c.is_control() || c == '\n' || c == '\t' {
                self.text.push(c);
            }
        }
    }

    fn line(&mut self) {
        if !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push('\n');
        }
    }

    /// The page or sheet that follows
    pub(crate) fn part(&mut self, what: char, name: &str) {
        self.line();
        self.text.push(PART);
        self.text.push(what);
        self.push(&name.replace(['\n', '\t'], " "));
        self.line();
    }

    /// A table's row, from 1, as its cells
    pub(crate) fn row(&mut self, n: u32, cells: &str) {
        self.line();
        self.text.push(ROW);
        self.text.push_str(&n.to_string());
        self.text.push(CELLS);
        self.push(&cells.replace('\n', " "));
        self.line();
    }

    pub(crate) fn end_line(&mut self) {
        self.line();
    }
}

fn plain(b: &[u8]) -> String {
    let wide = |of: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| of([c[0], c[1]])).collect::<Vec<_>>());
    match b {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        // not text, whatever its name says
        _ if b.iter().take(8192).any(|c| *c == 0) => String::new(),
        _ => String::from_utf8_lossy(b).into_owned(),
    }
}

/// a page that takes longer is left out
const PAGE_MS: u64 = 2_000;

fn pdf(b: &[u8], out: &mut Out) -> Option<()> {
    use commonty_pdf::{Cancel, Document, Limits};
    let cancel = Cancel::new();
    let doc = Document::open(b.to_vec(), Limits::default(), &cancel.within(PAGE_MS * 5)).ok()?;
    let pages = doc.pages(&cancel.within(PAGE_MS * 5)).ok()?;
    for (n, page) in pages.iter().enumerate() {
        if !out.more() {
            return None;
        }
        out.part('p', &(n + 1).to_string());
        match doc.page_text(page, &cancel.within(PAGE_MS)) {
            Ok(t) => out.push(&t.plain()),
            // said once all are read: the pages after it are read too
            Err(_) => return pdf_rest(&doc, &pages, n + 1, &cancel, out),
        }
    }
    Some(())
}

// after a page that did not read: the others, and never all of the file
fn pdf_rest(doc: &commonty_pdf::Document, pages: &[commonty_pdf::Page], from: usize, cancel: &commonty_pdf::Cancel, out: &mut Out) -> Option<()> {
    for (n, page) in pages.iter().enumerate().skip(from) {
        if !out.more() {
            break;
        }
        out.part('p', &(n + 1).to_string());
        if let Ok(t) = doc.page_text(page, &cancel.within(PAGE_MS)) {
            out.push(&t.plain());
        }
    }
    out.missed();
    None
}

#[cfg(test)]
mod tests;
