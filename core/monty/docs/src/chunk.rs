//! Chunks by heading: each chunk is one section's text (split further only when long), labelled with
//! its page and heading path, so a passage can be cited and linked.

use crate::page::Page;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chunk {
    /// `page#anchor` or `page#anchor-2` for the second part of a long section; the citation's key.
    pub id: String,
    pub page: String,
    /// The page's title, then the headings above this text.
    pub heading_path: Vec<String>,
    /// The anchor of the section's own heading ("" for text before the first heading).
    pub anchor: String,
    pub text: String,
}

/// Longest chunk in bytes; a fleet setting passed in, not a constant here.
pub fn chunk_page(page: &Page, max_bytes: usize) -> Vec<Chunk> {
    let max_bytes = max_bytes.max(200);
    let mut out = Vec::new();
    let mut path: Vec<(usize, String)> = Vec::new();
    let mut anchors: Vec<String> = Vec::new();
    let mut cur_anchor = String::new();
    let mut cur_path = vec![page.title.clone()];
    let mut buf = String::new();
    let mut fence: Option<String> = None;

    let flush = |buf: &mut String, anchor: &str, hp: &[String], out: &mut Vec<Chunk>| {
        let text = buf.trim();
        if !text.is_empty() {
            for (n, part) in split_long(text, max_bytes).into_iter().enumerate() {
                let base = if anchor.is_empty() { "top".to_string() } else { anchor.to_string() };
                let id = if n == 0 { format!("{}#{}", page.id, base) } else { format!("{}#{}-{}", page.id, base, n + 1) };
                out.push(Chunk { id, page: page.id.clone(), heading_path: hp.to_vec(), anchor: anchor.to_string(), text: part });
            }
        }
        buf.clear();
    };

    for line in page.body.lines() {
        let t = line.trim_start();
        if let Some(f) = &fence {
            if t.starts_with(f.as_str()) {
                fence = None;
            }
            buf.push_str(line);
            buf.push('\n');
            continue;
        }
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = Some(t[..3].to_string());
            buf.push_str(line);
            buf.push('\n');
            continue;
        }
        if let Some((level, title)) = heading(line) {
            flush(&mut buf, &cur_anchor, &cur_path, &mut out);
            while path.last().is_some_and(|(l, _)| *l >= level) {
                path.pop();
            }
            let title = plain(&title);
            path.push((level, title.clone()));
            cur_path = std::iter::once(page.title.clone())
                .chain(path.iter().map(|(_, t)| t.clone()).filter(|t| *t != page.title))
                .collect();
            cur_anchor = unique(slug(&title), &mut anchors);
            continue;
        }
        buf.push_str(line);
        buf.push('\n');
    }
    flush(&mut buf, &cur_anchor, &cur_path, &mut out);
    out
}

fn heading(line: &str) -> Option<(usize, String)> {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if !(1..=6).contains(&hashes) || line.as_bytes().get(hashes) != Some(&b' ') {
        return None;
    }
    let t = line[hashes..].trim().trim_end_matches('#').trim();
    (!t.is_empty()).then(|| (hashes, t.to_string()))
}

/// The website's own rule (workers/site/build.mjs `slug`): lower-case, every run of anything but a-z and 0-9
/// one `-`, none at the ends; markdown links, code marks and emphasis are dropped first, as its renderer does.
pub fn slug(title: &str) -> String {
    let t = plain(title).to_lowercase();
    let mut s = String::new();
    for c in t.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    s.trim_end_matches('-').to_string()
}

/// A heading's words without its Markdown: `[text](url)` is `text`; `*`, `_` and backticks go.
pub fn plain(t: &str) -> String {
    let mut out = String::new();
    let mut rest = t;
    while let Some(i) = rest.find('[') {
        let after = &rest[i + 1..];
        match (after.find("]("), after.find(')')) {
            (Some(a), Some(b)) if a < b => {
                out.push_str(&rest[..i]);
                out.push_str(&after[..a]);
                rest = &after[b + 1..];
            }
            _ => {
                out.push_str(&rest[..=i]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.chars().filter(|c| !matches!(c, '*' | '`')).collect::<String>().replace("__", "")
}

fn unique(base: String, seen: &mut Vec<String>) -> String {
    let base = if base.is_empty() { "section".to_string() } else { base };
    let mut cand = base.clone();
    let mut n = 1;
    while seen.contains(&cand) {
        n += 1;
        cand = format!("{base}-{n}");
    }
    seen.push(cand.clone());
    cand
}

/// Split at blank lines, then at line ends, then (a line longer than the cap) at a char boundary.
fn split_long(text: &str, max: usize) -> Vec<String> {
    if text.len() <= max {
        return vec![text.to_string()];
    }
    let mut parts = Vec::new();
    let mut cur = String::new();
    let push_piece = |piece: &str, cur: &mut String, parts: &mut Vec<String>| {
        if !cur.is_empty() && cur.len() + piece.len() + 2 > max {
            parts.push(std::mem::take(cur).trim().to_string());
        }
        if !cur.is_empty() {
            cur.push_str("\n\n");
        }
        cur.push_str(piece);
    };
    for para in text.split("\n\n") {
        if para.len() <= max {
            push_piece(para, &mut cur, &mut parts);
            continue;
        }
        for line in para.split('\n') {
            let mut rest = line;
            while rest.len() > max {
                let mut cut = max;
                while !rest.is_char_boundary(cut) {
                    cut -= 1;
                }
                push_piece(&rest[..cut], &mut cur, &mut parts);
                rest = &rest[cut..];
            }
            push_piece(rest, &mut cur, &mut parts);
        }
    }
    if !cur.trim().is_empty() {
        parts.push(cur.trim().to_string());
    }
    parts.retain(|p| !p.is_empty());
    parts
}
