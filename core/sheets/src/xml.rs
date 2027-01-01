//! XML tag by tag, each with its place in the text, so that one element is
//! replaced and every other byte stays. No entity of a file's own is known
use crate::{Refused, DAMAGED};
use std::borrow::Cow;

pub(crate) struct Tags<'a> {
    pub(crate) s: &'a str,
    pub(crate) at: usize,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Tag<'a> {
    /// without what stands before its colon, which is `prefix` with the colon
    pub(crate) name: &'a str,
    pub(crate) prefix: &'a str,
    attrs: &'a str,
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) open: bool,
    /// `<a/>` opens and closes
    pub(crate) close: bool,
}

impl<'a> Tags<'a> {
    pub(crate) fn new(s: &'a str) -> Self {
        Tags { s, at: 0 }
    }

    pub(crate) fn next(&mut self) -> Result<Option<Tag<'a>>, Refused> {
        let b = self.s.as_bytes();
        loop {
            let Some(from) = self.s[self.at..].find('<').map(|n| self.at + n) else {
                self.at = b.len();
                return Ok(None);
            };
            let rest = &self.s[from..];
            let past = |end: &str| rest.find(end).map(|n| from + n + end.len()).ok_or(DAMAGED);
            if rest.starts_with("<!--") {
                self.at = past("-->")?;
            } else if rest.starts_with("<![CDATA[") {
                self.at = past("]]>")?;
            } else if rest.starts_with("<?") {
                self.at = past("?>")?;
            } else if rest.starts_with("<!") {
                // a file that brings rules of its own is none Excel writes
                return Err(DAMAGED);
            } else {
                let (mut to, mut quote) = (from + 1, 0u8);
                loop {
                    let c = *b.get(to).ok_or(DAMAGED)?;
                    match c {
                        _ if quote == c && quote != 0 => quote = 0,
                        _ if quote != 0 => {}
                        b'"' | b'\'' => quote = c,
                        b'>' => break,
                        _ => {}
                    }
                    to += 1;
                }
                self.at = to + 1;
                let mut inner = &self.s[from + 1..to];
                let end = inner.starts_with('/');
                let alone = inner.ends_with('/') && !end;
                inner = if end { &inner[1..] } else if alone { &inner[..inner.len() - 1] } else { inner };
                let cut = inner.find(|c: char| c.is_ascii_whitespace()).unwrap_or(inner.len());
                let (full, attrs) = inner.split_at(cut);
                let colon = full.find(':').map_or(0, |n| n + 1);
                return Ok(Some(Tag { name: &full[colon..], prefix: &full[..colon], attrs, from, to: to + 1, open: !end, close: end || alone }));
            }
        }
    }

    /// The words from here to the next tag
    pub(crate) fn words(&mut self) -> Result<String, Refused> {
        let mut out = String::new();
        loop {
            let rest = &self.s[self.at..];
            let n = rest.find('<').ok_or(DAMAGED)?;
            out.push_str(&plain(&rest[..n]));
            self.at += n;
            let rest = &rest[n..];
            if let Some(own) = rest.strip_prefix("<![CDATA[") {
                let end = own.find("]]>").ok_or(DAMAGED)?;
                out.push_str(&own[..end]);
                self.at += 9 + end + 3;
            } else if rest.starts_with("<!--") {
                self.at += rest.find("-->").ok_or(DAMAGED)? + 3;
            } else {
                return Ok(out);
            }
        }
    }

    /// Past the end of `tag`, whatever is in it: where that is
    pub(crate) fn past(&mut self, tag: &Tag) -> Result<usize, Refused> {
        if tag.close {
            return Ok(tag.to);
        }
        let mut deep = 1;
        while let Some(t) = self.next()? {
            if t.open && !t.close {
                deep += 1;
            } else if !t.open {
                deep -= 1;
                if deep == 0 {
                    return Ok(t.to);
                }
            }
        }
        Err(DAMAGED)
    }
}

impl<'a> Tag<'a> {
    /// Its attributes: the name without what stands before the colon, the value
    /// as written, and where the value stands in the tag's attributes
    fn each(&self) -> impl Iterator<Item = (&'a str, &'a str)> {
        let mut rest = self.attrs;
        std::iter::from_fn(move || {
            let eq = rest.find('=')?;
            let name = rest[..eq].trim();
            let after = rest[eq + 1..].trim_start();
            let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            let end = after[1..].find(quote)?;
            let value = &after[1..1 + end];
            rest = &after[end + 2..];
            Some((name, value))
        })
    }

    pub(crate) fn attr(&self, key: &str) -> Option<Cow<'a, str>> {
        self.each().find(|(n, _)| n.rsplit(':').next() == Some(key)).map(|(_, v)| plain(v))
    }

    /// An attribute's name as it is written here, with what stands before its `:`
    pub(crate) fn full(&self, key: &str) -> Option<&'a str> {
        self.each().map(|(n, _)| n).find(|n| n.rsplit(':').next() == Some(key))
    }

    /// what stands behind a name written just so, `xmlns:c`
    pub(crate) fn said(&self, name: &str) -> Option<&'a str> {
        self.each().find(|(n, _)| *n == name).map(|(_, v)| v)
    }

    pub(crate) fn num(&self, key: &str) -> Option<u32> {
        self.attr(key)?.trim().parse().ok()
    }

    /// A switch, where it is said
    pub(crate) fn on(&self, key: &str) -> Option<bool> {
        self.attr(key).map(|v| v == "1" || v == "true")
    }

    /// The tag again with some attributes changed, added or taken off (`None`);
    /// `alone`: whether it closes itself
    pub(crate) fn with(&self, changes: &[(&str, Option<String>)], alone: bool) -> String {
        let mut out = format!("<{}{}", self.prefix, self.name);
        let mut put = vec![false; changes.len()];
        for (name, value) in self.each() {
            match changes.iter().position(|(k, _)| *k == name) {
                Some(i) => {
                    put[i] = true;
                    if let Some(v) = &changes[i].1 {
                        out.push_str(&format!(" {name}=\"{}\"", escaped(v)));
                    }
                }
                // as it was written, but its quotes
                None => out.push_str(&format!(" {name}=\"{}\"", value.replace('"', "&quot;"))),
            }
        }
        for (i, (name, value)) in changes.iter().enumerate() {
            if let (false, Some(v)) = (put[i], value) {
                out.push_str(&format!(" {name}=\"{}\"", escaped(v)));
            }
        }
        out.push_str(if alone { "/>" } else { ">" });
        out
    }
}

/// Written words as they are meant: XML's own five names and a character's number
fn plain(s: &str) -> Cow<'_, str> {
    if !s.contains('&') {
        return Cow::Borrowed(s);
    }
    let (mut out, mut rest) = (String::with_capacity(s.len()), s);
    while let Some(n) = rest.find('&') {
        out.push_str(&rest[..n]);
        rest = &rest[n..];
        let end = rest.as_bytes().iter().take(12).position(|c| *c == b';');
        let c = end.and_then(|e| match &rest[1..e] {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            x => {
                let n = x.strip_prefix('#')?;
                n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32)
            }
        });
        match (c, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

pub(crate) fn escaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// A cell's text as Excel writes what XML cannot hold: `_x000D_`
pub(crate) fn cell_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, c) in s.char_indices() {
        let coded = c == '_' && code(&s[i..]).is_some();
        if coded || (c.is_control() && c != '\n' && c != '\t') || matches!(c, '\u{fffe}' | '\u{ffff}') {
            out.push_str(&format!("_x{:04X}_", c as u32));
        } else {
            out.push(c);
        }
    }
    escaped(&out)
}
// "_x000D_…": the character it stands for
fn code(s: &str) -> Option<u32> {
    let h = s.strip_prefix("_x")?.get(..5)?;
    (h.ends_with('_') && h[..4].bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(&h[..4], 16).ok())?
}
pub(crate) fn cell_said(s: String) -> String {
    if !s.contains("_x") {
        return s;
    }
    let (mut out, mut i) = (String::with_capacity(s.len()), 0);
    while let Some(c) = s[i..].chars().next() {
        if let Some(n) = code(&s[i..]) {
            // (half of a pair is no character alone)
            out.push(char::from_u32(n).unwrap_or('\u{fffd}'));
            i += 7;
        } else {
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}
