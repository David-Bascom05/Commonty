//! Pages and Markdown (docs/design/pages.md, Export and import): a page's
//! blocks written as Markdown or HTML, and Markdown read back into blocks.
//! Ours, with no Markdown library: Pages' blocks are one short run of text
//! each, so a line at a time is enough. Imported text is only ever text: a
//! block's text is never HTML, and the HTML written escapes every character
//! that could start markup
use serde_json::{json, Value};

/// The most lines and the longest line an import takes
pub const MAX_LINES: usize = 50_000;
pub const MAX_LINE: usize = 20_000;

fn s<'a>(b: &'a Value, k: &str) -> &'a str {
    b[k].as_str().unwrap_or_default()
}

/// A page as Markdown: the title, then its blocks
pub fn export_markdown(title: &str, blocks: &[Value]) -> String {
    let mut out = format!("# {}\n\n", one_line(title));
    let mut number = 0;
    let mut last = "";
    for b in blocks {
        let (kind, text) = (s(b, "type"), s(b, "text"));
        number = if kind == "number" { number + 1 } else { 0 };
        let line = match kind {
            "h1" => format!("# {text}"),
            "h2" => format!("## {text}"),
            "h3" => format!("### {text}"),
            "bullet" => format!("- {text}"),
            "number" => format!("{number}. {text}"),
            "todo" => format!("- [{}] {text}", if b["checked"].as_bool().unwrap_or(false) { "x" } else { " " }),
            "quote" => text.lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n"),
            "code" => format!("```\n{}\n```", text.replace("```", "``\u{200b}`")),
            "divider" => "---".to_string(),
            _ => text.to_string(),
        };
        // list items stay together; everything else has a blank line between
        let together = matches!(kind, "bullet" | "number" | "todo") && last == kind;
        out.push_str(if together { "" } else if last.is_empty() { "" } else { "\n" });
        out.push_str(&line);
        out.push('\n');
        last = kind;
    }
    out
}

fn one_line(t: &str) -> String {
    t.replace(['\n', '\r'], " ")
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

/// A page as a whole HTML document, with no script and nothing loaded
pub fn export_html(title: &str, blocks: &[Value]) -> String {
    let mut body = String::new();
    let mut open = "";
    for b in blocks {
        let (kind, text) = (s(b, "type"), escape(s(b, "text")));
        let list = match kind { "bullet" | "todo" => "ul", "number" => "ol", _ => "" };
        if list != open {
            if !open.is_empty() { body.push_str(&format!("</{open}>\n")); }
            if !list.is_empty() { body.push_str(&format!("<{list}>\n")); }
            open = list;
        }
        body.push_str(&match kind {
            "h1" => format!("<h2>{text}</h2>\n"),
            "h2" => format!("<h3>{text}</h3>\n"),
            "h3" => format!("<h4>{text}</h4>\n"),
            "bullet" | "number" => format!("<li>{text}</li>\n"),
            "todo" => format!("<li>{} {text}</li>\n", if b["checked"].as_bool().unwrap_or(false) { "&#9745;" } else { "&#9744;" }),
            "quote" => format!("<blockquote>{text}</blockquote>\n"),
            "code" => format!("<pre>{text}</pre>\n"),
            "divider" => "<hr>\n".to_string(),
            _ => format!("<p>{text}</p>\n"),
        });
    }
    if !open.is_empty() { body.push_str(&format!("</{open}>\n")); }
    format!("<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\"><title>{t}</title></head>\n<body>\n<h1>{t}</h1>\n{body}</body></html>\n", t = escape(title))
}

/// Markdown read into a title and blocks `{type, text, checked?}`. The first
/// `# ` line before any other text is the title. Anything not understood is
/// plain text, and nothing is lost
pub fn import_markdown(text: &str) -> Result<(String, Vec<Value>), String> {
    let mut title = String::new();
    let mut blocks: Vec<Value> = vec![];
    let mut para = String::new();
    let mut fence: Option<String> = None;
    let mut count = 0;
    let flush = |para: &mut String, blocks: &mut Vec<Value>| {
        if !para.is_empty() {
            blocks.push(json!({ "type": "text", "text": std::mem::take(para) }));
        }
    };
    for line in text.lines() {
        count += 1;
        if count > MAX_LINES || line.len() > MAX_LINE {
            return Err("that file is too large for a page".into());
        }
        let line = line.trim_end_matches('\r');
        if let Some(code) = fence.as_mut() {
            if line.trim_start().starts_with("```") {
                blocks.push(json!({ "type": "code", "text": std::mem::take(code).trim_end_matches('\n') }));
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
        blocks.push(json!({ "type": "code", "text": code.trim_end_matches('\n') }));
    }
    flush(&mut para, &mut blocks);
    Ok((title, blocks))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(kind: &str, text: &str) -> Value { json!({ "type": kind, "text": text }) }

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

    #[test]
    fn limits_hold() {
        assert!(import_markdown(&"x".repeat(MAX_LINE + 1)).is_err());
        assert!(import_markdown(&"a\n".repeat(MAX_LINES + 1)).is_err());
        assert!(import_markdown("").unwrap().1.is_empty());
        // an unclosed fence keeps what it has
        assert_eq!(import_markdown("```\nabc").unwrap().1[0]["text"], "abc");
    }
}
