//! What an error may say to someone else (docs/design/app.md, Errors): the
//! app's own words, and never what a person wrote. The build collects every
//! text in our sources with its file and line; a message is matched against
//! them, and what is answered is made of those texts alone. Whatever stood
//! in a hole (`{name}`) is "…", unless it is one of our texts itself (an
//! error's cause) or a number of at most three digits
use std::path::Path;

const GONE: &str = "…";
const MOST: usize = 2000;
const DEEPEST: usize = 6;
/// Texts looked up for one message; one that asks for more is cut short
const LOOKS: usize = 200;
/// The system's own words for what went wrong, which are nobody's
const SYSTEM: &[&str] = &[
    "No such file or directory (os error {})", "Permission denied (os error {})", "Connection refused (os error {})",
    "Connection reset by peer (os error {})", "Connection timed out (os error {})", "Broken pipe (os error {})",
    "Network is unreachable (os error {})", "No route to host (os error {})", "No space left on device (os error {})",
    "Read-only file system (os error {})", "Input/output error (os error {})", "Resource temporarily unavailable (os error {})",
    "Too many open files (os error {})", "File exists (os error {})", "Directory not empty (os error {})", "{} (os error {})",
    "unexpected end of file", "failed to fill whole buffer", "operation timed out", "timed out",
];

/// A text of the sources: what stands between its holes, and where it is
#[derive(Debug, PartialEq)]
struct Phrase {
    parts: Vec<String>,
    letters: usize,
    at: String,
}

pub struct Phrases(Vec<Phrase>);

#[derive(Debug, PartialEq, serde::Serialize)]
pub struct Explained {
    pub plain: String,
    /// where our sources say it; "" for the system's
    #[serde(rename = "where")]
    pub at: String,
    /// what was in its holes and is ours too, the nearest first
    pub causes: Vec<String>,
}

impl Phrases {
    /// From what `collect` wrote
    pub fn read(table: &str) -> Self {
        let ours = table.lines().filter_map(|l| l.split_once('\t'));
        let mut all: Vec<Phrase> = ours.chain(SYSTEM.iter().map(|t| ("", *t))).filter_map(|(at, text)| phrase(at, text)).collect();
        // the one that says most first
        all.sort_by(|a, b| b.letters.cmp(&a.letters).then_with(|| a.parts.len().cmp(&b.parts.len())));
        Self(all)
    }

    /// `message` in our own words, or none of ours: None
    pub fn explain(&self, message: &str) -> Option<Explained> {
        let message: String = message.chars().take(MOST).collect();
        let mut causes = Vec::new();
        let (plain, at) = self.words(&message, 0, &mut causes, &mut { LOOKS })?;
        Some(Explained { plain, at, causes })
    }

    fn words(&self, text: &str, deep: usize, causes: &mut Vec<String>, left: &mut usize) -> Option<(String, String)> {
        let text = text.trim();
        if text.is_empty() || deep > DEEPEST || *left == 0 {
            return None;
        }
        *left -= 1;
        if let Some((p, holes)) = self.0.iter().find_map(|p| p.holes(text).map(|h| (p, h))) {
            let mut out = p.parts[0].clone();
            for (hole, part) in holes.iter().zip(&p.parts[1..]) {
                out.push_str(&self.hole(hole, deep, causes, left));
                out.push_str(part);
            }
            return Some((out, p.at.clone()));
        }
        // two texts put together where the program ran: "<ours>: <ours>"
        for (i, joint) in text.match_indices(": ").chain(text.match_indices("; ")).chain(text.match_indices(". ")) {
            let (head, tail) = (&text[..i], &text[i + joint.len()..]);
            let mut under = Vec::new();
            if let Some((l, at)) = self.words(head, deep + 1, &mut under, left) {
                causes.append(&mut under);
                return Some((format!("{l}{joint}{}", self.hole(tail, deep, causes, left)), at));
            }
        }
        None
    }

    fn hole(&self, text: &str, deep: usize, causes: &mut Vec<String>, left: &mut usize) -> String {
        if (1..=3).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit()) {
            return text.into();
        }
        let mut under = Vec::new();
        match self.words(text, deep + 1, &mut under, left) {
            Some((said, at)) => {
                causes.push(if at.is_empty() { said.clone() } else { format!("{said} ({at})") });
                causes.append(&mut under);
                said
            }
            None => GONE.into(),
        }
    }
}

impl Phrase {
    // what stands in its holes, if `text` is this one
    fn holes<'t>(&self, text: &'t str) -> Option<Vec<&'t str>> {
        let mut rest = text.strip_prefix(self.parts[0].as_str())?;
        let Some((last, middle)) = self.parts[1..].split_last() else { return rest.is_empty().then(Vec::new) };
        let mut holes = Vec::with_capacity(self.parts.len() - 1);
        for part in middle {
            let i = rest.find(part.as_str())?;
            holes.push(&rest[..i]);
            rest = &rest[i + part.len()..];
        }
        holes.push(rest.strip_suffix(last.as_str())?);
        Some(holes)
    }
}

fn phrase(at: &str, text: &str) -> Option<Phrase> {
    let mut parts = vec![String::new()];
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' if chars.peek() == Some(&c) => {
                chars.next();
                parts.last_mut()?.push(c);
            }
            '{' => {
                chars.by_ref().find(|c| *c == '}')?;
                // two holes side by side are one
                if parts.len() == 1 || !parts.last()?.is_empty() {
                    parts.push(String::new());
                }
            }
            c => parts.last_mut()?.push(c),
        }
    }
    let said: Vec<&str> = parts.iter().flat_map(|p| p.split(|c: char| !c.is_alphabetic())).filter(|w| w.len() > 1).collect();
    // one word of ours may be the whole of a name: two are said, or it is no
    // match for anything but itself in a hole
    let letters = said.iter().map(|w| w.len()).sum();
    (said.len() > 1).then_some(Phrase { parts, letters, at: at.into() })
}

/// Every text of the sources under `root`, a line each: where, a tab, the text
pub fn collect(root: &Path) -> String {
    let mut files = Vec::new();
    for dir in ["app", "core"] {
        walk(&root.join(dir), &mut files);
    }
    files.sort();
    let mut seen = std::collections::BTreeMap::<String, Vec<String>>::new();
    for f in files {
        // at build time: a source not read would be words silently missing
        let source = std::fs::read_to_string(&f).expect("a source file reads");
        let name = f.strip_prefix(root).unwrap_or(&f).to_string_lossy().replace('\\', "/");
        for (line, text) in texts(&source, f.extension().is_some_and(|e| e == "rs")) {
            if phrase("", &text).is_some() {
                seen.entry(text).or_default().push(format!("{name}:{line}"));
            }
        }
    }
    seen.into_iter()
        .map(|(text, at)| if at.len() > 3 { format!("{} and {} more\t{text}\n", at[0], at.len() - 1) } else { format!("{}\t{text}\n", at.join(" or ")) })
        .collect()
}

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).expect("a source folder reads") {
        let e = e.expect("a source folder reads");
        let (p, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
        // the tests' and the walk's words are never an error's, and SYSTEM is not ours
        if ["test", "walk", "e2e", "fixture", "phrases"].iter().any(|t| name.contains(t)) || ["vendor", "target", "node_modules", "benches", "examples"].contains(&name.as_str()) {
            continue;
        }
        if p.is_dir() {
            walk(&p, out);
        } else if name.ends_with(".rs") || name.ends_with(".js") {
            out.push(p);
        }
    }
}

// a source's texts and their lines. Rust's end at `#[cfg(test)]` before a
// module; a page's `${..}` is a hole like Rust's `{..}`. A checkout with
// Windows line endings reads the same: the lines are taken without them
fn texts(source: &str, rust: bool) -> Vec<(usize, String)> {
    let unix;
    let source = if source.contains("\r\n") { unix = source.replace("\r\n", "\n"); unix.as_str() } else { source };
    let source = if rust { source.split("#[cfg(test)]\nmod ").next().unwrap_or(source) } else { source };
    let c: Vec<char> = source.chars().collect();
    let (mut i, mut line, mut out) = (0, 1, Vec::new());
    while i < c.len() {
        let next = c.get(i + 1).copied();
        match c[i] {
            '\n' => line += 1,
            '/' if next == Some('/') => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            '/' if next == Some('*') => {
                i += 2;
                while i < c.len() && !(c[i] == '*' && c.get(i + 1) == Some(&'/')) {
                    line += usize::from(c[i] == '\n');
                    i += 1;
                }
                i += 1;
            }
            // Rust's lifetimes and characters are no texts
            '\'' if rust => {
                if next == Some('\\') {
                    i += 3;
                    while i < c.len() && c[i] != '\'' && c[i] != '\n' {
                        i += 1;
                    }
                } else if c.get(i + 2) == Some(&'\'') {
                    i += 2;
                }
            }
            '`' if rust => {}
            quote @ ('"' | '\'' | '`') => {
                let (from, mut text, mut whole) = (line, String::new(), false);
                i += 1;
                while i < c.len() {
                    match c[i] {
                        d if d == quote => {
                            whole = true;
                            break;
                        }
                        '\\' => {
                            i += 1;
                            match c.get(i) {
                                // a line carried on: its indent is not there
                                Some('\n') => {
                                    line += 1;
                                    while c.get(i + 1).is_some_and(|d| d.is_whitespace()) {
                                        i += 1;
                                        line += usize::from(c[i] == '\n');
                                    }
                                }
                                Some(d @ ('"' | '\'' | '`' | '\\')) => text.push(*d),
                                _ => text.push(' '),
                            }
                        }
                        '$' if quote == '`' && c.get(i + 1) == Some(&'{') => {
                            let mut open = 0;
                            while i < c.len() {
                                line += usize::from(c[i] == '\n');
                                open += i32::from(c[i] == '{') - i32::from(c[i] == '}');
                                if c[i] == '}' && open == 0 {
                                    break;
                                }
                                i += 1;
                            }
                            text.push_str("{}");
                        }
                        d @ ('{' | '}') if !rust => text.extend([d, d]),
                        '\n' if !rust && quote != '`' => break,
                        d => {
                            line += usize::from(d == '\n');
                            text.push(d);
                        }
                    }
                    i += 1;
                }
                if whole && text.contains(' ') && text.len() < 400 && !text.contains(['\n', '\t', '<']) {
                    out.push((from, text));
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "a.rs:1\tcould not open {name}\na.rs:2\tthe boxes did not answer within {} seconds\n\
        b.rs:3\tthe storage service: {e}\nb.rs:4\t{} can open the files, but {what}: {e}\nc.js:5\tCould not restart {}: {}\n\
        c.rs:6\tnot a name of {app}'s\nc.rs:7\t{a}: {b}\nc.rs:8\tnot found here\nd.rs:9\tkept {{as is}} for {n} days\n";
    fn plain(m: &str) -> Option<String> { Phrases::read(TABLE).explain(m).map(|x| x.plain) }

    #[test]
    fn what_was_in_a_hole_is_left_out() {
        assert_eq!(plain("could not open Divorce papers.pdf").as_deref(), Some("could not open …"));
        assert_eq!(plain("not a name of ann's").as_deref(), Some("not a name of …'s"));
        assert_eq!(plain("not found here").as_deref(), Some("not found here"));
        assert_eq!(plain("kept {as is} for 30 days").as_deref(), Some("kept {as is} for 30 days"));
    }

    #[test]
    fn a_cause_that_is_ours_is_said_with_its_place() {
        let x = Phrases::read(TABLE).explain("Could not restart build: the storage service: the boxes did not answer within 20 seconds").unwrap();
        assert_eq!(x.plain, "Could not restart …: the storage service: the boxes did not answer within 20 seconds");
        assert_eq!(x.at, "c.js:5");
        assert_eq!(x.causes, ["the storage service: the boxes did not answer within 20 seconds (b.rs:3)", "the boxes did not answer within 20 seconds (a.rs:2)"]);
        assert_eq!(plain("the storage service: Connection refused (os error 111)").as_deref(), Some("the storage service: Connection refused (os error 111)"));
        assert_eq!(plain("not found here: secret.txt").as_deref(), Some("not found here: …"));
    }

    #[test]
    fn nothing_of_a_persons_comes_through() {
        // names as awkward as a person can make them, in every hole there is
        let secrets = ["Zanzibar", "Zanzibar papers.pdf", "Zanzibar: could not open", "could not open Zanzibar", "4821 0912 Zanzibar", "482109",
            "{Zanzibar}", "a: Zanzibar: b", "the storage service: Zanzibar", "Zanzibar\nnot found here", "", "…", "Zanzibar (os error 2)", "ß: Zanzibar"];
        let p = Phrases::read(TABLE);
        for a in secrets {
            for b in secrets {
                for m in [format!("could not open {a}"), format!("Could not restart {a}: {b}"), format!("{a} can open the files, but {b}: {a}"), format!("the storage service: {a}; {b}"),
                    format!("{a}: {b}"), a.into(), format!("{a} not found here {b}")] {
                    if let Some(x) = p.explain(&m) {
                        let all = format!("{} {} {}", x.plain, x.at, x.causes.join(" "));
                        assert!(!all.contains("Zanzibar") && !all.contains("4821") && !all.contains("0912"), "{m:?}: {all:?}");
                    }
                }
            }
        }
        assert_eq!(p.explain("Zanzibar"), None);
        assert!(p.explain(&"could not open ".repeat(5000)).is_some());
        // and none keeps the app busy
        let from = std::time::Instant::now();
        for m in ["Zanzibar a: b: ", "a; b. c: ", "the storage service: ", ": ", "a: could not open "] {
            p.explain(&m.repeat(500));
        }
        assert!(from.elapsed().as_secs() < 5, "{:?}", from.elapsed());
    }

    #[test]
    fn a_sources_texts_and_lines() {
        let rust = "// \"not this one\"\nfn f<'a>() { g('\"', '\\'', \"the first {x} here\");\n  let s = \"it goes \\\n     on here\"; }\n#[cfg(test)]\nmod tests { \"in a test\" }";
        assert_eq!(texts(rust, true), [(2, "the first {x} here".to_string()), (3, "it goes on here".to_string())]);
        let page = "a('one word'); /* 'nor this' */\nfail(`Could not open ${x ? `a ${b}` : \"c\"}: ${e}`); t = \"a {b} c\";";
        assert_eq!(texts(page, false), [(1, "one word".to_string()), (2, "Could not open {}: {}".to_string()), (2, "a {{b}} c".to_string())]);
    }

    #[test]
    fn a_source_with_windows_line_endings_reads_the_same() {
        let rust = "fn f() { g(\"the first {x} here\");\n  let s = \"it goes \\\n     on here\"; }\n#[cfg(test)]\nmod tests { \"in a test\" }";
        let crlf = rust.replace('\n', "\r\n");
        assert_eq!(texts(&crlf, true), texts(rust, true));
        assert_eq!(texts(&crlf, true), [(1, "the first {x} here".to_string()), (2, "it goes on here".to_string())]);
    }

    #[test]
    fn our_own_sources_are_found() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("app/device/src/devkey.rs").exists() {
            return; // built alone, with none of the others beside it
        }
        let p = Phrases::read(&collect(&root));
        assert!(p.0.len() > 3000, "{}", p.0.len());
        let x = p.explain("the device PIN must be exactly 6 digits").unwrap();
        assert_eq!(x.plain, "the device PIN must be exactly 6 digits");
        assert!(x.at.starts_with("app/device/src/devkey.rs:"), "{}", x.at);
    }
}
