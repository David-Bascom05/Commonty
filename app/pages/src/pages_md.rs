//! Pages and Markdown (docs/design/pages.md, Export and import): a page's
//! blocks written as Markdown or HTML, and Markdown read back into blocks.
//! Ours, with no Markdown library: Pages' blocks are one short run of text
//! each, so a line at a time is enough. Imported text is only ever text: a
//! block's text is never HTML, and the HTML written escapes every character
//! that could start markup
use serde_json::{json, Value};

/// The most lines an import takes
pub const MAX_LINES: usize = 50_000;

/// A photo where its picture does not go along
pub(crate) const PHOTO: &str = "Photo";

fn s<'a>(b: &'a Value, k: &str) -> &'a str {
    b[k].as_str().unwrap_or_default()
}

// a block's words with what is marked in them, `write` for each run
fn runs(b: &Value, write: fn(&Value) -> String) -> Option<String> {
    Some(b["spans"].as_array()?.iter().map(write).collect())
}
fn marked(r: &Value, mark: &str) -> bool {
    r["marks"].as_array().is_some_and(|m| m.iter().any(|x| x == mark))
}
// Markdown has bold, italic, struck, code and links; the rest is said by its words
fn md_run(r: &Value) -> String {
    let text = s(r, "text");
    let words = text.trim();
    // marks touch the words: a space inside them would end them for most readers
    if words.is_empty() || words.contains('\n') { return text.into(); }
    let mut t = words.to_string();
    if marked(r, "code") && !t.contains('`') { t = format!("`{t}`"); }
    for (mark, sign) in [("strike", "~~"), ("italic", "*"), ("bold", "**")] {
        if marked(r, mark) { t = format!("{sign}{t}{sign}"); }
    }
    if let Some(to) = r["link"].as_str().filter(|u| crate::pages::web_address(u)) {
        t = format!("[{}](<{}>)", t.replace(['[', ']'], ""), to.replace(['<', '>'], ""));
    }
    if let Some(to) = leads(r) { t = format!("[{}]({to})", t.replace(['[', ']'], "")); }
    let lead = text.len() - text.trim_start().len();
    format!("{}{t}{}", &text[..lead], &text[lead + words.len()..])
}
// where something among all pages in one file stands (whole.rs): the mark of its place
// and nothing else, so no address another device wrote
fn leads(v: &Value) -> Option<&str> { v["href"].as_str().filter(|h| !h.is_empty() && h.bytes().all(|b| b.is_ascii_alphanumeric())) }
fn html_run(r: &Value) -> String {
    if let Some(src) = r["src"].as_str() { return format!("<img src=\"{}\" alt=\"{}\" style=\"height:1.2em;vertical-align:-0.2em\">", escape(src), escape(s(r, "text"))); }
    let mut t = escape(s(r, "text"));
    for (mark, tag) in [("code", "code"), ("strike", "s"), ("underline", "u"), ("italic", "i"), ("bold", "b")] {
        if marked(r, mark) { t = format!("<{tag}>{t}</{tag}>"); }
    }
    for (key, what) in [("color", "color"), ("highlight", "background")] {
        if let Some((words, behind)) = tone(s(r, key)) {
            t = format!("<span style=\"{what}:{}\">{t}</span>", if key == "color" { words } else { behind });
        }
    }
    if let Some(to) = leads(r) { return format!("<a href=\"{to}\">{t}</a>"); }
    match r["link"].as_str().filter(|u| crate::pages::web_address(u)) {
        Some(to) => format!("<a href=\"{}\" rel=\"noreferrer noopener\">{t}</a>", escape(to)),
        None => t,
    }
}
// a colour's name as the words' tone and the one behind them (app/web/shared/kit/tones.js)
fn tone(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "grey" => ("#5B635E", "#E8EBE9"), "brown" => ("#7A5239", "#F0E6DE"), "orange" => ("#A8500F", "#FBE6D3"),
        "yellow" => ("#80610A", "#FAF0C8"), "green" => ("#1F6B4A", "#DDF0E6"), "blue" => ("#1F5A96", "#DCEAF8"),
        "purple" => ("#6A4397", "#EBE1F6"), "pink" => ("#A0366F", "#F9E0EC"), "red" => ("#A83232", "#F9DEDC"),
        _ => return None,
    })
}

/// How deep each line stands as it is shown, at most one more than the line
/// before it, and what counts it in a numbered list (0 in none)
pub fn outline(blocks: &[Value]) -> Vec<(usize, usize)> {
    let mut at: Vec<usize> = vec![];
    blocks.iter().map(|b| {
        let d = (b["depth"].as_u64().unwrap_or(0) as usize).min(at.len());
        at.resize(d + 1, 0);
        at[d] = if s(b, "type") == "number" { at[d] + 1 } else { 0 };
        (d, at[d])
    }).collect()
}

/// A page as Markdown: the title, then its blocks
pub fn export_markdown(title: &str, blocks: &[Value]) -> String {
    let mut out = format!("# {}\n\n", one_line(title));
    let mut last = "";
    // how far in what stands inside each line above begins: behind a list's sign
    let mut far = vec![0];
    for (b, (depth, number)) in blocks.iter().zip(outline(blocks)) {
        let kind = s(b, "type");
        let rich = if kind == "code" { None } else { runs(b, md_run) };
        let text = rich.as_deref().unwrap_or(s(b, "text"));
        let line = match kind {
            "h1" => format!("# {text}"),
            "h2" => format!("## {text}"),
            "h3" => format!("### {text}"),
            "bullet" | "toggle" => format!("- {text}"),
            "number" => format!("{number}. {text}"),
            "todo" => format!("- [{}] {text}", if b["checked"].as_bool().unwrap_or(false) { "x" } else { " " }),
            "path" => text.to_string(),
            "toc" => headings(blocks).iter().map(|(d, t)| format!("{}- {}", "  ".repeat(*d), one_line(t))).chain((!text.is_empty()).then(|| format!("\n{text}"))).collect::<Vec<_>>().join("\n"),
            "callout" => format!("{} {text}", s(b, "icon")).trim_start().lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n"),
            "quote" => text.lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n"),
            "code" => format!("```{}\n{}\n```", b["language"].as_str().filter(|l| crate::pages::a_language(l)).unwrap_or_default(), text.replace("```", "``\u{200b}`")),
            // words another device wrote in the line it was made of
            "divider" if !text.is_empty() => format!("---\n\n{text}"),
            "divider" => "---".to_string(),
            "table" => md_table(b, text),
            "file" | "photo" | "preview" if b["src"].is_string() => format!("![{}]({}){}{}", one_line(said(b)).replace(['[', ']'], ""), s(b, "src"), if text.is_empty() { String::new() } else { format!("\n\n{text}") }, caption(b).map(|c| format!("\n\n{}", md_run(&json!({ "text": c })))).unwrap_or_default()),
            "file" => format!("File: {}{}", match leads(b) { Some(to) => format!("[{}]({to})", s(b, "name").replace(['[', ']'], "")), None => s(b, "name").to_string() }, caption(b).map(|c| format!("\n\n{}", md_run(&json!({ "text": c })))).unwrap_or_default()),
            "photo" => format!("{PHOTO}{}", caption(b).map(|c| format!("\n\n{}", md_run(&json!({ "text": c })))).unwrap_or_default()),
            _ => text.to_string(),
        };
        // list items stay together; everything else has a blank line between
        let list = |k: &str| matches!(k, "bullet" | "number" | "todo" | "toggle");
        let deep = far.len() > depth + 1 || far.get(depth).is_some_and(|f| *f > 0);
        let together = list(kind) && (last == kind || (deep && list(last)));
        far.truncate(depth + 1);
        let from = far[depth];
        far.push(from + match kind { "number" => number.to_string().len() + 2, k if list(k) => 2, _ => 0 });
        let line = if from > 0 { line.lines().map(|l| if l.is_empty() { String::new() } else { format!("{}{l}", " ".repeat(from)) }).collect::<Vec<_>>().join("\n") } else { line };
        out.push_str(if together || last.is_empty() { "" } else { "\n" });
        out.push_str(&line);
        out.push('\n');
        last = kind;
    }
    out
}

fn one_line(t: &str) -> String {
    t.replace(['\n', '\r'], " ")
}

/// The headings, each with how far in it stands
pub fn headings(blocks: &[Value]) -> Vec<(usize, String)> {
    let all: Vec<(usize, String)> = blocks.iter().filter_map(|b| {
        let d = ["h1", "h2", "h3"].iter().position(|h| b["type"] == *h)?;
        (!s(b, "text").trim().is_empty()).then(|| (d, s(b, "text").to_string()))
    }).collect();
    let top = all.iter().map(|h| h.0).min().unwrap_or(0);
    all.into_iter().map(|(d, t)| (d - top, t)).collect()
}

/// A table's cells, row by row, each written by `write`
pub fn cells(b: &Value, write: impl Fn(&Value) -> String) -> Vec<Vec<String>> {
    let rows = b["table"]["rows"].as_array().into_iter().flatten();
    rows.map(|r| r["cells"].as_array().into_iter().flatten().map(&write).collect()).collect()
}

// Markdown's tables have a head: an empty one where this one has none
fn md_table(b: &Value, under: &str) -> String {
    let mut rows = cells(b, |c| runs(c, md_run).unwrap_or_else(|| s(c, "text").to_string()).trim().replace('|', "\\|").replace('\n', "<br>"));
    let n = b["table"]["cols"].as_array().map_or(1, Vec::len);
    if b["table"]["header"] != true || rows.is_empty() { rows.insert(0, vec![String::new(); n]); }
    let line = |r: &Vec<String>| format!("| {} |", r.join(" | "));
    let mut out = vec![line(&rows[0]), line(&vec!["---".into(); n])];
    out.extend(rows[1..].iter().map(line));
    if !under.is_empty() { out.extend([String::new(), under.to_string()]); }
    out.join("\n")
}

fn html_table(b: &Value, under: &str) -> String {
    let (header, side) = (b["table"]["header"] == true, b["table"]["side"] == true);
    let mut out = "<table border=\"1\" cellspacing=\"0\" cellpadding=\"6\">\n".to_string();
    for (i, r) in cells(b, |c| runs(c, html_run).unwrap_or_else(|| escape(s(c, "text"))).replace('\n', "<br>")).iter().enumerate() {
        out.push_str("<tr>");
        for (j, c) in r.iter().enumerate() {
            let tag = if (header && i == 0) || (side && j == 0) { "th" } else { "td" };
            out.push_str(&format!("<{tag}>{c}</{tag}>"));
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</table>\n");
    if !under.is_empty() { out.push_str(&format!("<p>{under}</p>\n")); }
    out
}

/// The characters that could start markup in HTML, as text
pub fn escape(t: &str) -> String {
    let mut o = String::with_capacity(t.len());
    for c in t.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c => o.push(c),
        }
    }
    o
}

/// The words under a picture or a file
pub(crate) fn caption(b: &Value) -> Option<&str> { b["caption"].as_str().filter(|c| !c.is_empty()) }
// what a picture is called where it is not seen
fn said(b: &Value) -> &str { b["alt"].as_str().filter(|a| !a.is_empty()).unwrap_or(s(b, "name")) }

// the comments on a line, as pages_comments.rs gives them along
fn comments(said: &Value) -> String {
    said.as_array().into_iter().flatten().map(|t| {
        let on = t["words"].as_str().map(|w| format!("<i>{}</i><br>", escape(w))).unwrap_or_default();
        let each: Vec<String> = t["replies"].as_array().into_iter().flatten().map(|r| format!("<b>{}</b> <small>{}{}</small><br>{}", escape(s(r, "by")), day(r["at"].as_u64().unwrap_or(0)), if r["edited"].is_u64() { ", edited" } else { "" }, escape(s(r, "text")).replace('\n', "<br>"))).collect();
        format!("<div style=\"margin:6px 0 10px 20px;padding:6px 12px;border-left:3px solid #C5CCC8;font-size:0.9em\">{on}{}{}</div>\n", each.join("<br>"), if t["resolved"] == true { "<br><small>Resolved</small>" } else { "" })
    }).collect()
}
// the day of a time in milliseconds, as 2026-12-29
fn day(ms: u64) -> String {
    let (y, m, d) = commonty_pages_core::formula::civil_from_days((ms / 86_400_000) as i64);
    format!("{y}-{m:02}-{d:02}")
}

/// A page as a whole HTML document, with no script and nothing loaded
pub fn export_html(title: &str, blocks: &[Value]) -> String {
    let picture = |b: &Value| {
        let side = match s(b, "align") { "" => String::new(), a => format!(" style=\"text-align:{}\"", escape(a)) };
        let wide = b["width"].as_u64().map(|w| format!(";width:{w}%")).unwrap_or_default();
        let under = caption(b).map(|c| format!("<br><small>{}</small>", escape(c))).unwrap_or_default();
        format!("<p{side}><img src=\"{}\" alt=\"{}\" style=\"max-width:{}{wide}\">{under}</p>\n", escape(s(b, "src")), escape(said(b)), if b["type"] == "preview" { "240px" } else { "100%" })
    };
    let mut body = String::new();
    let mut open = ("", 0);
    for (b, (depth, number)) in blocks.iter().zip(outline(blocks)) {
        let (kind, text) = (s(b, "type"), runs(b, html_run).unwrap_or_else(|| escape(s(b, "text"))));
        let list = match kind { "bullet" | "todo" => "ul", "number" => "ol", _ => "" };
        let deep = if depth > 0 { format!(" style=\"margin-left:{}px\"", depth * 26) } else { String::new() };
        if (list, depth) != open {
            if !open.0.is_empty() { body.push_str(&format!("</{}>\n", open.0)); }
            let start = if number > 1 { format!(" start=\"{number}\"") } else { String::new() };
            if !list.is_empty() { body.push_str(&format!("<{list}{start}{deep}>\n")); }
            open = (list, depth);
        }
        let line = match kind {
            "h1" => format!("<h2>{text}</h2>\n"),
            "h2" => format!("<h3>{text}</h3>\n"),
            "h3" => format!("<h4>{text}</h4>\n"),
            "bullet" | "number" => format!("<li>{text}</li>\n"),
            "todo" => format!("<li>{} {text}</li>\n", if b["checked"].as_bool().unwrap_or(false) { "&#9745;" } else { "&#9744;" }),
            "quote" => format!("<blockquote>{text}</blockquote>\n"),
            "callout" => {
                let behind = tone(s(b, "tone")).or_else(|| tone("grey")).map_or("", |t| t.1);
                format!("<p style=\"background:{behind};padding:10px 12px\">{} {text}</p>\n", escape(s(b, "icon")))
            }
            // (where the page is among the person's own is nothing for its reader)
            "path" => if text.is_empty() { String::new() } else { format!("<p>{text}</p>\n") },
            "toc" => {
                let list: String = headings(blocks).iter().map(|(d, t)| format!("<li style=\"margin-left:{}px\">{}</li>\n", d * 20, escape(t))).collect();
                format!("<ul>\n{list}</ul>\n{}", if text.is_empty() { String::new() } else { format!("<p>{text}</p>\n") })
            }
            "code" => format!("<pre>{text}</pre>\n"),
            "divider" if !text.is_empty() => format!("<hr>\n<p>{text}</p>\n"),
            "divider" => "<hr>\n".to_string(),
            "table" => html_table(b, &text),
            "file" | "photo" if b["src"].is_string() => picture(b),
            "preview" if b["src"].is_string() => format!("{}<p>{text}</p>\n", picture(b)),
            "photo" => format!("<p>{PHOTO}</p>\n{}", caption(b).map(|c| format!("<p>{}</p>\n", escape(c))).unwrap_or_default()),
            "file" => format!("<p>File: {}</p>\n{}", match leads(b) { Some(to) => format!("<a href=\"{to}\">{}</a>", escape(s(b, "name"))), None => escape(s(b, "name")) }, caption(b).map(|c| format!("<p>{}</p>\n", escape(c))).unwrap_or_default()),
            "toggle" => format!("<p>&#9662; {text}</p>\n"),
            "said" => String::new(),
            _ => format!("<p>{text}</p>\n"),
        };
        // what people said about it stands under it
        let line = match comments(&b["said"]) {
            said if said.is_empty() => line,
            said => match line.strip_suffix("</li>\n") { Some(l) => format!("{l}{said}</li>\n"), None => line + &said },
        };
        body.push_str(&if depth > 0 && list.is_empty() { format!("<div{deep}>{line}</div>\n") } else { line });
    }
    if !open.0.is_empty() { body.push_str(&format!("</{}>\n", open.0)); }
    format!("<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'{pictures}\"><title>{t}</title></head>\n<body>\n<h1>{t}</h1>\n{body}</body></html>\n", t = escape(title), pictures = if body.contains("<img src=\"data:") { "; img-src data:" } else if body.contains("<img src=") { "; img-src 'self' file:" } else { "" })
}

/// Markdown read into a title and blocks `{type, text, checked?}`. The first
/// `# ` line before any other text is the title. Anything not understood is
/// plain text, and nothing is lost
pub fn import_markdown(text: &str) -> Result<(String, Vec<Value>), String> {
    let mut title = String::new();
    let mut blocks: Vec<Value> = vec![];
    let mut para = String::new();
    let mut fence: Option<String> = None;
    // the language of the code read now, as its fence says
    let mut language: Option<String> = None;
    let coded = |code: String, language: Option<String>| { let mut b = json!({ "type": "code", "text": code.trim_end_matches('\n') }); if let Some(l) = language { b["language"] = json!(l); } b };
    let mut count = 0;
    let text = marks(text, "").0;
    let flush = |para: &mut String, blocks: &mut Vec<Value>| {
        if !para.is_empty() {
            blocks.push(json!({ "type": "text", "text": std::mem::take(para) }));
        }
    };
    for line in text.lines() {
        count += 1;
        if count > MAX_LINES {
            return Err("that file is too large for a page".into());
        }
        let line = line.trim_end_matches('\r');
        if let Some(code) = fence.as_mut() {
            if line.trim_start().starts_with("```") {
                blocks.push(coded(std::mem::take(code), language.take()));
                fence = None;
            } else {
                code.push_str(line);
                code.push('\n');
            }
            continue;
        }
        let t = line.trim_start();
        if t.starts_with("```") {
            flush(&mut para, &mut blocks);
            fence = Some(String::new());
            language = line.trim_start().trim_start_matches('`').split([' ', ',', '{']).next().map(str::to_lowercase).filter(|l| crate::pages::a_language(l));
            continue;
        }
        if t.is_empty() {
            flush(&mut para, &mut blocks);
            continue;
        }
        let one = |kind: &str, rest: &str| json!({ "type": kind, "text": rest.trim() });
        let block = if let Some(r) = t.strip_prefix("### ") { Some(one("h3", r)) }
            else if let Some(r) = t.strip_prefix("## ") { Some(one("h2", r)) }
            else if let Some(r) = t.strip_prefix("# ") {
                if title.is_empty() && blocks.is_empty() && para.is_empty() { title = r.trim().to_string(); continue; }
                Some(one("h1", r))
            }
            else if t == "---" || t == "***" || t == "___" { Some(json!({ "type": "divider", "text": "" })) }
            else if let Some(r) = t.strip_prefix("- [ ] ").or_else(|| t.strip_prefix("* [ ] ")) { Some(json!({ "type": "todo", "text": r.trim(), "checked": false })) }
            else if let Some(r) = t.strip_prefix("- [x] ").or_else(|| t.strip_prefix("- [X] ")).or_else(|| t.strip_prefix("* [x] ")) { Some(json!({ "type": "todo", "text": r.trim(), "checked": true })) }
            else if let Some(r) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or_else(|| t.strip_prefix("+ ")) { Some(one("bullet", r)) }
            else if let Some(r) = t.strip_prefix("> ") { Some(one("quote", r)) }
            else if let Some((n, r)) = t.split_once(". ").filter(|(n, _)| !n.is_empty() && n.len() < 10 && n.bytes().all(|b| b.is_ascii_digit())) { let _ = n; Some(one("number", r)) }
            else { None };
        match block {
            Some(b) => {
                flush(&mut para, &mut blocks);
                blocks.push(b);
            }
            None => {
                if !para.is_empty() { para.push('\n'); }
                para.push_str(t);
            }
        }
    }
    if let Some(code) = fence {
        blocks.push(coded(code, language));
    }
    flush(&mut para, &mut blocks);
    Ok(named(title, short(blocks)))
}

// lines longer than a page takes, in parts that end after a space where there is one
fn short(blocks: Vec<Value>) -> Vec<Value> {
    let most = crate::pages::MAX_TEXT;
    let mut out = vec![];
    for b in blocks {
        let mut rest = s(&b, "text");
        // (code stays one piece)
        while rest.len() > most && b["type"] != "code" {
            let mut n = most;
            while !rest.is_char_boundary(n) { n -= 1; }
            let n = rest[..n].rfind(char::is_whitespace).filter(|i| *i > most / 2).map_or(n, |i| i + rest[i..].chars().next().map_or(1, |c| c.len_utf8()));
            let mut part = b.clone();
            part["text"] = json!(rest[..n]);
            out.push(part);
            rest = &rest[n..];
        }
        let mut last = b.clone();
        last["text"] = json!(rest);
        out.push(last);
    }
    out
}

// ---- pictures and files in a text ----

// where one stands while the text is read: its number between two of these, which no
// text has (they are taken out first)
const MARK: char = '\u{FFFC}';

// an address as a file's place, when it is one beside the text and no page
fn beside(target: &str) -> Option<String> {
    let t = target.split(['#', '?']).next().unwrap_or_default();
    if t.is_empty() || t.contains("://") || t.starts_with("mailto:") || t.starts_with("data:") || t.starts_with('/') { return None; }
    let mut bytes = vec![];
    let raw = t.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        match (raw[i], raw.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(b)) => { bytes.push(b); i += 3; }
            (b, _) => { bytes.push(b); i += 1; }
        }
    }
    String::from_utf8(bytes).ok()
}

// a picture written into the text itself: its kind and its bytes in base64
fn inside(target: &str) -> Option<(&'static str, String)> {
    let (kind, data) = target.strip_prefix("data:image/")?.split_once(";base64,")?;
    let end = match kind { "png" => "png", "jpeg" | "jpg" => "jpg", "gif" => "gif", "webp" => "webp", "svg+xml" => "svg", _ => return None };
    Some((end, data.chars().filter(|c| !c.is_whitespace()).collect()))
}

// one found: said by `name` where it does not come in
fn one(name: &str, target: &str, picture: bool, list: &mut Vec<Value>) -> Option<String> {
    let target = target.trim().trim_start_matches('<').trim_end_matches('>');
    let v = if let Some((end, data)) = inside(target) {
        let n: String = name.chars().filter(|c| !matches!(*c, '/' | '\\' | MARK) && !c.is_control()).take(60).collect();
        json!({ "name": format!("{}.{end}", if n.trim().is_empty() { "Picture" } else { n.trim() }), "base64": data })
    } else {
        let path = beside(target)?;
        let file = path.rsplit('/').next().unwrap_or_default().to_string();
        let end = file.rsplit_once('.').map(|(_, e)| e.to_lowercase())?;
        if !picture && matches!(end.as_str(), "md" | "markdown" | "txt" | "html" | "htm" | "csv") { return None; }
        json!({ "name": file, "path": path })
    };
    let at = list.len();
    list.push(v);
    let last = &mut list[at];
    let said = if name.trim().is_empty() { s(last, "name").to_string() } else { name.trim().to_string() };
    last["at"] = json!(at);
    last["said"] = json!(said);
    last["picture"] = json!(picture);
    Some(format!("{MARK}{at}{MARK}"))
}

// a text with its pictures and files as marks, and what they are. Code stays as it is
fn marks(text: &str, path: &str) -> (String, Vec<Value>) {
    let text = text.replace(MARK, "");
    let mut list = vec![];
    if path.ends_with(".html") || path.ends_with(".htm") {
        let (mut out, mut rest) = (String::new(), text.as_str());
        while let Some(i) = rest.to_ascii_lowercase().find("<img") {
            let Some(end) = rest[i..].find('>') else { break };
            let tag = &rest[i..i + end + 1];
            let of = |k: &str| {
                let at = tag.to_ascii_lowercase().find(&format!(" {k}="))? + k.len() + 2;
                let q = tag[at..].chars().next().filter(|c| matches!(c, '"' | '\''))?;
                tag[at + 1..].split(q).next().map(unescape)
            };
            out.push_str(&rest[..i]);
            let name = of("alt").unwrap_or_default();
            match of("src").and_then(|t| one(&name, &t, true, &mut list)) { Some(m) => out.push_str(&m), None => out.push_str(&name.replace('<', "&lt;")) }
            rest = &rest[i + end + 1..];
        }
        out.push_str(rest);
        return (out, list);
    }
    let mut code = false;
    let mut out = String::with_capacity(text.len().min(1 << 20));
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("```") { code = !code; }
        if code { out.push_str(line); continue; }
        let mut rest = line;
        while let Some(i) = rest.find('[') {
            let picture = rest[..i].ends_with('!');
            let before = &rest[..if picture { i - 1 } else { i }];
            // Obsidian's ![[picture.png|300]]
            let got = if let Some(r) = rest[i..].strip_prefix("[[").filter(|_| picture) {
                r.find("]]").and_then(|e| Some((one("", r[..e].split('|').next()?, true, &mut list)?, i + 2 + e + 2)))
            } else {
                rest[i..].find("](").and_then(|m| {
                    let (name, from) = (&rest[i + 1..i + m], i + m + 2);
                    if name.contains('[') { return None; }
                    let end = from + if rest[from..].starts_with('<') { rest[from..].find(">)")? + 1 } else { closes(&rest[from..])? };
                    let target = rest[from..end].split(" \"").next()?;
                    Some((one(name, target, picture, &mut list)?, end + 1))
                })
            };
            match got {
                Some((m, to)) => { out.push_str(before); out.push_str(&m); rest = &rest[to..]; }
                None => { out.push_str(&rest[..i + 1]); rest = &rest[i + 1..]; }
            }
        }
        out.push_str(rest);
    }
    (out, list)
}

// where the bracket of an address closes, past those in it
fn closes(t: &str) -> Option<usize> {
    let mut deep = 0;
    t.char_indices().find_map(|(i, c)| match c { '(' => { deep += 1; None } ')' if deep == 0 => Some(i), ')' => { deep -= 1; None } _ => None })
}

/// The pictures and files a text has: `{ at, name, said, picture }` with `path`, its place
/// beside the text, or `base64`, itself
pub fn found(text: &str, path: &str) -> Vec<Value> { marks(text, path).1 }

/// The lines with each picture and file on one of its own: `files` has where it is kept,
/// `{ name, size }` by its number. One that is not there is said by its words
pub fn placed(blocks: Vec<Value>, found: &[Value], files: &Value) -> Vec<Value> {
    let mut out = vec![];
    for b in blocks {
        let text = s(&b, "text");
        if !text.contains(MARK) { out.push(b); continue; }
        let mut words = String::new();
        let mut first = true;
        let mut line = |words: &mut String, out: &mut Vec<Value>| {
            let t = words.trim().to_string();
            words.clear();
            if t.is_empty() { return; }
            let mut l = if first { b.clone() } else { json!({ "type": "text" }) };
            l["text"] = json!(t);
            first = false;
            out.push(l);
        };
        for (i, part) in text.split(MARK).enumerate() {
            let of = part.parse::<usize>().ok().filter(|_| i % 2 == 1).and_then(|n| found.get(n));
            match of {
                Some(f) => match &files[f["at"].to_string()] {
                    k if k["name"].is_string() => { line(&mut words, &mut out); out.push(json!({ "type": "file", "text": "", "name": k["name"], "size": k["size"] })); }
                    _ => words.push_str(s(f, "said")),
                },
                None => words.push_str(part),
            }
        }
        line(&mut words, &mut out);
    }
    out
}

/// The most notes one Evernote export may hold
pub const MAX_NOTES: usize = 5_000;

pub(crate) fn unescape(t: &str) -> String {
    let mut o = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(i) = rest.find('&') {
        o.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|e| *e <= 10) else { o.push('&'); rest = &rest[1..]; continue };
        match &rest[1..end] {
            "amp" => o.push('&'),
            "lt" => o.push('<'),
            "gt" => o.push('>'),
            "quot" => o.push('"'),
            "apos" => o.push('\''),
            "nbsp" => o.push(' '),
            e if e.starts_with("#x") => match u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32) { Some(c) => o.push(c), None => o.push_str(&rest[..=end]) },
            e if e.starts_with('#') => match e[1..].parse::<u32>().ok().and_then(char::from_u32) { Some(c) => o.push(c), None => o.push_str(&rest[..=end]) },
            _ => o.push_str(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    o.push_str(rest);
    o
}

// the text between the first `<tag ...>` and its `</tag>`
fn between<'a>(s: &'a str, tag: &str) -> Option<&'a str> {
    let open = s.find(&format!("<{tag}>")).or_else(|| s.find(&format!("<{tag} ")))?;
    let from = s[open..].find('>')? + open + 1;
    let to = s[from..].find(&format!("</{tag}>"))? + from;
    Some(&s[from..to])
}

/// An Evernote note's ENML (XHTML with `en-todo`) read into blocks. Tags are
/// read, never kept: what comes out is plain text in blocks
pub fn enml_blocks(enml: &str) -> Vec<Value> {
    let mut blocks: Vec<Value> = vec![];
    let mut cur = String::new();
    let mut kind = "text";
    let mut checked: Option<bool> = None;
    let flush = |cur: &mut String, kind: &mut &str, checked: &mut Option<bool>, blocks: &mut Vec<Value>| {
        let t = unescape(cur).trim().to_string();
        if !t.is_empty() || *checked == Some(true) {
            let mut b = json!({ "type": if checked.is_some() { "todo" } else { *kind }, "text": t });
            if let Some(c) = *checked { b["checked"] = json!(c); }
            blocks.push(b);
        }
        cur.clear();
        *kind = "text";
        *checked = None;
    };
    let mut rest = enml;
    while let Some(i) = rest.find('<') {
        cur.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find('>') else { break };
        let tag = rest[1..end].trim();
        let name = tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_lowercase();
        let closing = tag.starts_with('/');
        match (name.as_str(), closing) {
            ("div" | "p" | "br" | "ul" | "ol" | "en-note" | "blockquote" | "pre" | "table" | "tr", _) | ("li" | "h1" | "h2" | "h3", true) => flush(&mut cur, &mut kind, &mut checked, &mut blocks),
            ("li", false) => { flush(&mut cur, &mut kind, &mut checked, &mut blocks); kind = "bullet"; }
            ("h1", false) => { flush(&mut cur, &mut kind, &mut checked, &mut blocks); kind = "h1"; }
            ("h2", false) => { flush(&mut cur, &mut kind, &mut checked, &mut blocks); kind = "h2"; }
            ("h3", false) => { flush(&mut cur, &mut kind, &mut checked, &mut blocks); kind = "h3"; }
            ("en-todo", false) => { flush(&mut cur, &mut kind, &mut checked, &mut blocks); checked = Some(tag.contains("checked=\"true\"")); }
            _ => {}
        }
        rest = &rest[end + 1..];
    }
    cur.push_str(rest);
    flush(&mut cur, &mut kind, &mut checked, &mut blocks);
    blocks
}

/// An HTML page (a note exported from Apple Notes or OneNote) as a title and
/// blocks: the text of its body, tags read and dropped, scripts and styles
/// left out whole
pub fn import_html(html: &str) -> (String, Vec<Value>) {
    let html = &marks(html, ".html").0;
    let lower = html.to_ascii_lowercase();
    // what is not content: whole elements removed before anything is read
    let mut clean = String::with_capacity(html.len());
    let mut at = 0;
    while at < html.len() {
        let hit = ["<script", "<style", "<!--"].iter().filter_map(|t| lower[at..].find(t).map(|i| (i + at, *t))).min();
        let Some((i, tag)) = hit else { clean.push_str(&html[at..]); break };
        clean.push_str(&html[at..i]);
        let end = match tag { "<script" => "</script>", "<style" => "</style>", _ => "-->" };
        at = lower[i..].find(end).map_or(html.len(), |e| i + e + end.len());
    }
    let title = between(&clean, "title").map(unescape).unwrap_or_default().trim().to_string();
    let body = between(&clean, "body").unwrap_or(&clean);
    let mut blocks = enml_blocks(body);
    let title = if title.is_empty() && blocks.first().is_some_and(|b| b["type"] == "h1") { blocks.remove(0)["text"].as_str().unwrap_or_default().to_string() } else { title };
    named(title, short(blocks))
}

// a title goes in one object whole: one longer than a text may be is the
// page's first text, its beginning the title
fn named(title: String, mut blocks: Vec<Value>) -> (String, Vec<Value>) {
    if title.len() <= crate::pages::MAX_TEXT { return (title, blocks); }
    let short = title.chars().take(200).collect();
    blocks.insert(0, json!({ "type": "text", "text": title }));
    (short, blocks)
}

/// An Evernote export (.enex) read into (title, blocks) for each note
pub fn import_enex(xml: &str) -> Result<Vec<(String, Vec<Value>)>, String> {
    let mut out = vec![];
    let mut rest = xml;
    while let Some(i) = rest.find("<note>") {
        let after = &rest[i + 6..];
        let Some(j) = after.find("</note>") else { break };
        let note = &after[..j];
        rest = &after[j + 7..];
        if out.len() >= MAX_NOTES { return Err("that export has too many notes".into()); }
        let title = between(note, "title").map(unescape).unwrap_or_default();
        let content = between(note, "content").unwrap_or_default().trim();
        let enml = match content.strip_prefix("<![CDATA[") { Some(c) => c.strip_suffix("]]>").unwrap_or(c).to_string(), None => unescape(content) };
        out.push(named(if title.trim().is_empty() { "Untitled".to_string() } else { title.trim().to_string() }, enml_blocks(&enml)));
    }
    if out.is_empty() { return Err("no notes in that file".into()); }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(kind: &str, text: &str) -> Value { json!({ "type": kind, "text": text }) }

    #[test]
    fn words_behind_a_divider_are_exported_after_it() {
        let blocks = [json!({ "type": "divider", "text": "" }), json!({ "type": "divider", "text": "a <word>" })];
        assert_eq!(export_markdown("T", &blocks), "# T\n\n---\n\n---\n\na <word>\n");
        assert!(export_html("T", &blocks).contains("<hr>\n<hr>\n<p>a &lt;word&gt;</p>\n"));
        let (_, back) = import_markdown(&export_markdown("T", &blocks)).unwrap();
        assert_eq!(back.iter().map(|b| b["text"].as_str().unwrap()).collect::<Vec<_>>(), ["", "", "a <word>"]);
    }

    #[test]
    fn markdown_round_trips() {
        let blocks = vec![b("h2", "Plan"), b("text", "Some words."), b("bullet", "one"), b("bullet", "two"),
            json!({ "type": "todo", "text": "done", "checked": true }), b("number", "first"), b("quote", "wise"), b("code", "let x = 1;"), b("divider", "")];
        let md = export_markdown("Reno", &blocks);
        let (title, back) = import_markdown(&md).unwrap();
        assert_eq!(title, "Reno");
        let kinds: Vec<&str> = back.iter().map(|x| x["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["h2", "text", "bullet", "bullet", "todo", "number", "quote", "code", "divider"]);
        assert_eq!(back[4]["checked"], true);
        assert_eq!(back[7]["text"], "let x = 1;");
    }

    #[test]
    fn marks_links_and_colours_are_exported() {
        let run = |text: &str, marks: Value, key: &str, v: &str| { let mut r = json!({ "text": text, "marks": marks }); if !key.is_empty() { r[key] = json!(v); } r };
        let mut line = b("text", "a bold word, a site, red & a trap");
        line["spans"] = json!([run("a ", json!([]), "", ""), run("bold ", json!(["bold", "italic"]), "", ""), run("site", json!([]), "link", "https://a.example/x?y=\"1"),
            run(" red & ", json!([]), "color", "red"), run("trap", json!([]), "link", "javascript:alert(1)"), run("x", json!(["code"]), "highlight", "\" onclick=\"x")]);
        let blocks = [line];
        assert_eq!(export_markdown("T", &blocks), "# T\n\na ***bold*** [site](<https://a.example/x?y=\"1>) red & trap`x`\n");
        let html = export_html("T", &blocks);
        assert!(html.contains("<p>a <b><i>bold </i></b><a href=\"https://a.example/x?y=&quot;1\" rel=\"noreferrer noopener\">site</a><span style=\"color:#A83232\"> red &amp; </span>trap<code>x</code></p>"), "{html}");
        assert!(!html.contains("javascript") && !html.contains("onclick"));
    }

    #[test]
    fn code_keeps_its_language() {
        let (_, l) = import_markdown("```Rust,ignore\nlet x = 1;\n```\n```\nplain\n```\n```py\nopen").unwrap();
        assert_eq!(l, [json!({ "type": "code", "text": "let x = 1;", "language": "rust" }), b("code", "plain"), json!({ "type": "code", "text": "open", "language": "py" })]);
        assert!(export_markdown("t", &l).contains("```rust\nlet x = 1;\n```"));
        assert!(export_markdown("t", &[json!({ "type": "code", "text": "x", "language": "a`b\n" })]).contains("```\nx\n```"));
    }

    #[test]
    fn a_fence_in_code_cannot_end_the_fence() {
        let md = export_markdown("t", &[b("code", "a\n```\nb"), b("text", "after")]);
        let (_, back) = import_markdown(&md).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[1]["text"], "after");
    }

    #[test]
    fn html_is_escaped_and_loads_nothing() {
        let bad = "<script>alert(1)</script> & \"x\" 'y'";
        let html = export_html("<img src=x onerror=alert(1)>", &[b("text", bad), b("bullet", bad), b("code", bad)]);
        assert!(!html.contains("<script>") && !html.contains("<img"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("default-src 'none'"));
        assert_eq!(html.matches("<ul>").count(), 1);
    }

    #[test]
    fn imported_html_stays_text() {
        let (_, back) = import_markdown("<b onclick=x>hi</b>\n\n[a](javascript:alert(1))").unwrap();
        assert_eq!(back[0]["text"], "<b onclick=x>hi</b>");
        assert_eq!(back[0]["type"], "text");
    }

    const ENEX: &str = r#"<?xml version="1.0"?><en-export><note><title>Shopping &amp; more</title><content><![CDATA[<?xml version="1.0"?><en-note><div>Buy:</div><ul><li>milk</li><li>eggs &amp; ham</li></ul><div><en-todo checked="true"/>done</div><div><en-todo/>not yet</div><h2>Later</h2><div>x&nbsp;y<br/>z</div><en-media hash="abc"/></en-note>]]></content></note><note><title></title><content>&lt;en-note&gt;&lt;div&gt;plain&lt;/div&gt;&lt;/en-note&gt;</content></note></en-export>"#;

    #[test]
    fn an_evernote_export_is_read_into_notes() {
        let notes = import_enex(ENEX).unwrap();
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].0, "Shopping & more");
        let kinds: Vec<(&str, &str)> = notes[0].1.iter().map(|b| (b["type"].as_str().unwrap(), b["text"].as_str().unwrap())).collect();
        assert_eq!(kinds, [("text", "Buy:"), ("bullet", "milk"), ("bullet", "eggs & ham"), ("todo", "done"), ("todo", "not yet"), ("h2", "Later"), ("text", "x y"), ("text", "z")]);
        assert_eq!(notes[0].1[3]["checked"], true);
        assert_eq!(notes[0].1[4]["checked"], false);
        assert_eq!((notes[1].0.as_str(), notes[1].1[0]["text"].as_str()), ("Untitled", Some("plain")));
    }

    #[test]
    fn an_evernote_note_never_keeps_markup() {
        let n = import_enex("<note><title>t</title><content><![CDATA[<en-note><div>&lt;script&gt;alert(1)&lt;/script&gt;<script>bad()</script></div></en-note>]]></content></note>").unwrap();
        // the escaped text is text; the tags are read and dropped
        assert_eq!(n[0].1[0]["text"], "<script>alert(1)</script>bad()");
        assert!(import_enex("not an export").is_err());
        assert!(import_enex(&"<note><title>a</title><content>x</content></note>".repeat(MAX_NOTES + 1)).is_err());
    }

    #[test]
    fn exported_notes_html_is_read_as_text() {
        let (t, b) = import_html("<html><head><title>Trip</title><style>p{color:red}</style><script>alert(1)</script></head><body><!-- hidden --><h1>Heading</h1><div>pack &amp; go</div><ul><li>tent</li></ul></body></html>");
        assert_eq!(t, "Trip");
        let flat: Vec<(&str, &str)> = b.iter().map(|x| (x["type"].as_str().unwrap(), x["text"].as_str().unwrap())).collect();
        assert_eq!(flat, [("h1", "Heading"), ("text", "pack & go"), ("bullet", "tent")]);
        let (t2, b2) = import_html("<body><h1>Only a heading first</h1><div>x</div></body>");
        assert_eq!((t2.as_str(), b2.len()), ("Only a heading first", 1));
        assert!(!format!("{b:?}").contains("alert") && !format!("{b:?}").contains("hidden") && !format!("{b:?}").contains("color"));
    }

    #[test]
    fn limits_hold() {
        assert_eq!(import_markdown(&"x".repeat(crate::pages::MAX_TEXT + 1)).unwrap().1.len(), 2, "a long line is lines of a page");
        assert!(import_markdown(&"a\n".repeat(MAX_LINES + 1)).is_err());
        assert!(import_markdown("").unwrap().1.is_empty());
        // an unclosed fence keeps what it has
        assert_eq!(import_markdown("```\nabc").unwrap().1[0]["text"], "abc");
    }
}
