// Words with the marks on them, from one text into another
use super::*;

/// Words with their marks into a text, and with no others: a mark that ends
/// where they are put does not run on over them
pub(super) fn put(d: &mut Doc, id: &str, at: usize, words: &[Span]) -> Result<(), String> {
    let text: String = words.iter().map(|s| s.text.as_str()).collect();
    if text.is_empty() { return Ok(()); }
    d.splice(id, at, 0, &text).map_err(err)?;
    let end = at + utf16(&text);
    let blocks = d.blocks();
    let now = blocks.iter().find(|b| b.id == id).ok_or("no such block")?;
    let over: std::collections::BTreeSet<String> = part(&now.text, at, end).into_iter().flat_map(|s| s.marks.into_keys()).collect();
    for k in over { d.mark(id, at, end, &k, &Value::Null).map_err(err)?; }
    let mut from = at;
    for s in words {
        let to = from + utf16(&s.text);
        for (k, v) in &s.marks { d.mark(id, from, to, k, v).map_err(err)?; }
        from = to;
    }
    Ok(())
}

/// The words from `start` to `end` of a text, with their marks
pub(super) fn part(text: &[Span], start: usize, end: usize) -> Vec<Span> {
    let mut out = vec![];
    let mut at = 0;
    for s in text {
        let units: Vec<u16> = s.text.encode_utf16().collect();
        let (from, to) = (start.clamp(at, at + units.len()) - at, end.clamp(at, at + units.len()) - at);
        if from < to { out.push(Span { text: String::from_utf16_lossy(&units[from..to]), marks: s.marks.clone() }); }
        at += units.len();
    }
    out
}
