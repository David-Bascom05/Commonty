// A person's own emoji in a text (docs/design/app.md, Emoji): the name between
// colons under a mark that names the page's copy of the picture. The page also
// keeps which picture each name is: where only the name came through (an app that
// does not know the mark, a text pasted), it finds its picture again here
use super::*;
use commonty_app_core::emoji::a_name;

pub(super) const EMOJI: &str = "emoji";

/// The page's own picture of each name
pub(super) fn pictures(d: &Doc) -> Vec<(String, String)> {
    d.entries(EMOJI).into_iter().filter_map(|(name, p)| {
        let path = p.as_str().filter(|p| fits(EMOJI, p))?.to_string();
        (a_name(&name).as_deref() == Ok(&name)).then(|| (format!(":{name}:"), path))
    }).collect()
}

/// Keeps which picture the marked words are
pub(super) fn named(d: &mut Doc, words: &str, path: &str) -> Result<(), String> {
    let Some(name) = words.strip_prefix(':').and_then(|w| w.strip_suffix(':')).filter(|n| a_name(n).as_deref() == Ok(*n)) else { return Ok(()) };
    if d.entries(EMOJI).get(name).and_then(Value::as_str) == Some(path) { return Ok(()); }
    d.put_entry(EMOJI, name, &json!(path)).map_err(err)
}

/// The same for a copy of the page
pub(super) fn with(from: &Doc, d: &mut Doc) -> Result<(), String> {
    for (name, path) in pictures(from) { named(d, &name, &path)?; }
    Ok(())
}

/// The same for lines that go to another page, which keeps its own of a name
pub(super) fn lend(names: &[(String, String)], d: &mut Doc) -> Result<(), String> {
    let has = pictures(d);
    for (name, path) in names.iter().filter(|(n, _)| !has.iter().any(|h| h.0 == *n)) { named(d, name, path)?; }
    Ok(())
}

// a run in the pieces its names make; None: there is none in it
fn pieces(run: &Value, names: &[(String, String)]) -> Option<Vec<Value>> {
    let has = |k: &str| run["marks"].as_array().is_some_and(|m| m.iter().any(|x| x == k));
    if run[EMOJI].is_string() || run["page"].is_string() || has("code") { return None; }
    let (mut rest, mut out) = (run["text"].as_str()?, vec![]);
    let piece = |t: &str| { let mut r = run.clone(); r["text"] = json!(t); r };
    while let Some((at, (name, path))) = names.iter().filter_map(|n| Some((rest.find(&n.0)?, n))).min_by_key(|(at, _)| *at) {
        if at > 0 { out.push(piece(&rest[..at])); }
        let mut r = piece(name);
        r[EMOJI] = json!(path);
        out.push(r);
        rest = &rest[at + name.len()..];
    }
    if out.is_empty() { return None; }
    if !rest.is_empty() { out.push(piece(rest)); }
    Some(out)
}

fn find(b: &mut Value, names: &[(String, String)]) {
    for r in b.get_mut("table").and_then(|t| t.get_mut("rows")).and_then(Value::as_array_mut).into_iter().flatten() {
        for c in r.get_mut("cells").and_then(Value::as_array_mut).into_iter().flatten() { find(c, names); }
    }
    // (in code a name is only words)
    if b["type"] == "code" || !b["text"].as_str().is_some_and(|t| names.iter().any(|(n, _)| t.contains(n))) { return; }
    let runs = b["spans"].as_array().cloned().unwrap_or_else(|| vec![json!({ "text": b["text"], "marks": [] })]);
    let mut any = false;
    let all: Vec<Value> = runs.into_iter().flat_map(|r| match pieces(&r, names) { Some(p) => { any = true; p } None => vec![r] }).collect();
    if any { b["spans"] = json!(all); }
}

/// Gives the names in these blocks of the page their picture, where the mark is gone
pub(super) fn found(d: &Doc, blocks: &mut [Value]) {
    let names = pictures(d);
    if names.is_empty() { return; }
    for b in blocks { find(b, &names); }
}
