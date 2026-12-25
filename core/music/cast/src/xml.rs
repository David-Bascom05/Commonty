//! The little XML the renderers speak: the text of a tag, a tag's attribute,
//! and the repeats of a tag. Entities (the five and numbers) are decoded;
//! nothing else is: no DTD, no external entity, no namespace handling beyond
//! reading a tag by its full name as written (`u:Play`).

pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(end) = tail.find(';').filter(|e| *e <= 10) else { out.push('&'); rest = &tail[1..]; continue };
        let ent = &tail[1..end];
        let ch = match ent {
            "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" => Some('\''),
            _ => ent.strip_prefix("#x").and_then(|h| u32::from_str_radix(h, 16).ok()).or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok())).and_then(char::from_u32),
        };
        match ch { Some(c) => out.push(c), None => out.push_str(&tail[..=end]) }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Text for a tag's content or an attribute: the five entities escaped, controls dropped.
pub fn escape(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).map(|c| match c {
        '&' => "&amp;".to_string(), '<' => "&lt;".into(), '>' => "&gt;".into(), '"' => "&quot;".into(), '\'' => "&apos;".into(), c => c.to_string(),
    }).collect()
}

fn opens_at(s: &str, name: &str, from: usize) -> Option<(usize, usize)> {
    let mut at = from;
    while let Some(i) = s[at..].find(&format!("<{name}")) {
        let start = at + i;
        let after = start + 1 + name.len();
        match s[after..].chars().next() {
            Some('>') => return Some((start, after + 1)),
            Some(c) if c.is_whitespace() || c == '/' => { let end = s[after..].find('>')? + after; return Some((start, end + 1)); }
            _ => at = after,
        }
    }
    None
}

/// The text of the first `<name>…</name>`, decoded and trimmed.
pub fn text(s: &str, name: &str) -> Option<String> {
    let (start, body) = opens_at(s, name, 0)?;
    if s[start..body].ends_with("/>") { return Some(String::new()); }
    let close = s[body..].find(&format!("</{name}>"))? + body;
    Some(unescape(s[body..close].trim()))
}

/// Every `<name>…</name>`'s inside, in order (undecoded: they hold tags).
pub fn each<'a>(s: &'a str, name: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some((start, body)) = opens_at(s, name, from) {
        if s[start..body].ends_with("/>") { from = body; continue; }
        let Some(c) = s[body..].find(&format!("</{name}>")) else { break };
        out.push(&s[body..body + c]);
        from = body + c;
    }
    out
}
