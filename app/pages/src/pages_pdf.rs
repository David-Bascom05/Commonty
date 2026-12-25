//! A page as a PDF (docs/design/pages.md, Export): ours, with no PDF
//! library. Text only, in the standard Helvetica every reader has, so nothing
//! is embedded and nothing is fetched. Latin-1 text is kept; any other
//! character becomes `?` rather than a wrong glyph. Pages of A4, wrapped by
//! an average glyph width
use serde_json::Value;

const W: f32 = 595.0;
const H: f32 = 842.0;
const MARGIN: f32 = 56.0;
/// The most pages a document is cut into (a limit, not a promise of length)
pub const MAX_PAGES: usize = 500;

/// A character in WinAnsi (the PDF's Latin-1), or `?`
fn win_ansi(c: char) -> u8 {
    match c {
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
        _ => b'?',
    }
}

fn escape(text: &str) -> Vec<u8> {
    let mut o = vec![];
    for c in text.chars() {
        match win_ansi(c) {
            b'(' => o.extend_from_slice(b"\\("),
            b')' => o.extend_from_slice(b"\\)"),
            b'\\' => o.extend_from_slice(b"\\\\"),
            b => o.push(b),
        }
    }
    o
}

// lines no wider than `width` points at `size`, breaking at spaces
fn wrap(text: &str, size: f32, width: f32) -> Vec<String> {
    let per = (width / (size * 0.5)).max(8.0) as usize;
    let mut out = vec![];
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            // a word longer than a line is cut
            let mut w = word;
            while w.chars().count() > per {
                let cut: String = w.chars().take(per).collect();
                if !line.is_empty() { out.push(std::mem::take(&mut line)); }
                out.push(cut.clone());
                w = &w[cut.len()..];
            }
            if line.chars().count() + w.chars().count() + usize::from(!line.is_empty()) > per && !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            if !line.is_empty() { line.push(' '); }
            line.push_str(w);
        }
        out.push(line);
    }
    out
}

// size, bold, how far in, text (with what stands before it)
type Line = (f32, bool, f32, String);
// the text goes beside the line before it
const BESIDE: char = '\u{2}';

// A table's rows in columns of one width; where those are too narrow to read, a
// row's cells behind each other
fn table(b: &Value) -> Vec<Line> {
    let rows = crate::pages_md::cells(b, |c| c["text"].as_str().unwrap_or_default().to_string());
    let n = rows.first().map_or(1, Vec::len).max(1);
    let (size, wide) = (10.0, (W - 2.0 * MARGIN) / n as f32);
    let mut out = vec![];
    for (i, r) in rows.iter().enumerate() {
        let head = i == 0 && b["table"]["header"] == true;
        let gap = |l: &str| format!("\u{1}4\u{1}{l}");
        if n > 6 {
            let all = r.iter().map(String::as_str).collect::<Vec<_>>().join(" | ");
            for (k, l) in wrap(&all, size, W - 2.0 * MARGIN).iter().enumerate() { out.push((size, head, 0.0, if k == 0 { gap(l) } else { l.clone() })); }
            continue;
        }
        let cells: Vec<Vec<String>> = r.iter().map(|c| wrap(c, size, wide - 8.0)).collect();
        for k in 0..cells.iter().map(Vec::len).max().unwrap_or(0) {
            for (j, c) in cells.iter().enumerate() {
                let l = c.get(k).map_or("", String::as_str);
                let bold = head || (j == 0 && b["table"]["side"] == true);
                out.push((size, bold, wide * j as f32, if j > 0 { format!("{BESIDE}{l}") } else if k == 0 { gap(l) } else { l.to_string() }));
            }
        }
    }
    out
}

/// The title and blocks (`{type, text, checked?}`) as the bytes of a PDF
pub fn export_pdf(title: &str, blocks: &[Value]) -> Vec<u8> {
    // (size, bold, indent, text) lines, with the space before each
    let mut lines: Vec<Line> = vec![];
    let add = |lines: &mut Vec<Line>, size: f32, bold: bool, indent: f32, gap: f32, text: String| {
        for (i, l) in wrap(&text, size, W - 2.0 * MARGIN - indent).into_iter().enumerate() {
            lines.push((size, bold, indent, if i == 0 && gap > 0.0 { format!("\u{1}{gap}\u{1}{l}") } else { l }));
        }
    };
    add(&mut lines, 22.0, true, 0.0, 0.0, title.to_string());
    for (b, (depth, n)) in blocks.iter().zip(crate::pages_md::outline(blocks)) {
        if b["type"] == "table" {
            for l in table(b) { lines.push(l); }
            if b["text"].as_str().is_none_or(str::is_empty) { continue; }
        }
        let (kind, text) = (b["type"].as_str().unwrap_or("text"), b["text"].as_str().unwrap_or_default());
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
            "toc" => {
                for (d, t) in crate::pages_md::headings(blocks) { add(&mut lines, 11.0, false, 14.0 * d as f32, 2.0, t); }
                if !text.is_empty() { add(&mut lines, 11.0, false, 0.0, 5.0, text.into()); }
            }
            "divider" => add(&mut lines, 11.0, false, 0.0, 4.0, "-----".into()),
            "file" => add(&mut lines, 11.0, false, 0.0, 4.0, format!("File: {}", b["name"].as_str().unwrap_or_default())),
            _ => add(&mut lines, 11.0, false, 0.0, 5.0, text.into()),
        }
    }
    // lines onto pages
    let mut pages: Vec<Vec<u8>> = vec![];
    let mut cur: Vec<u8> = vec![];
    let mut y = H - MARGIN;
    for (size, bold, indent, raw) in lines {
        let (gap, text) = match raw.strip_prefix('\u{1}').and_then(|r| r.split_once('\u{1}')) {
            Some((g, t)) => (g.parse::<f32>().unwrap_or(0.0), t.to_string()),
            None => (0.0, raw),
        };
        let (lead, text) = match text.strip_prefix(BESIDE) { Some(t) => (0.0, t.to_string()), None => (size * 1.35, text) };
        if lead > 0.0 && y - gap - lead < MARGIN && !cur.is_empty() {
            if pages.len() + 1 >= MAX_PAGES { break; }
            pages.push(std::mem::take(&mut cur));
            y = H - MARGIN;
        }
        y -= gap + lead;
        cur.extend_from_slice(format!("BT /{} {size} Tf {} {y:.1} Td (", if bold { "F2" } else { "F1" }, MARGIN + indent).as_bytes());
        cur.extend(escape(&text));
        cur.extend_from_slice(b") Tj ET\n");
    }
    pages.push(cur);
    // the objects: 1 catalog, 2 pages, 3 and 4 the fonts, then a page and its content each
    let mut objs: Vec<Vec<u8>> = vec![];
    let kids: String = (0..pages.len()).map(|i| format!("{} 0 R ", 5 + 2 * i)).collect();
    objs.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    objs.push(format!("<< /Type /Pages /Kids [ {kids}] /Count {} >>", pages.len()).into_bytes());
    objs.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec());
    objs.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_vec());
    for (i, content) in pages.iter().enumerate() {
        objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {W} {H}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>", 6 + 2 * i).into_bytes());
        let mut s = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
        s.extend_from_slice(content);
        s.extend_from_slice(b"endstream");
        objs.push(s);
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
        assert!(wrap("a b c", 11.0, 100.0).len() == 1 && wrap(&"z".repeat(500), 11.0, 100.0).len() > 5);
    }

    #[test]
    fn an_empty_page_is_still_a_pdf() {
        let t = text(&export_pdf("", &[]));
        assert!(t.contains("/Count 1") && t.ends_with("%%EOF\n"));
    }
}
