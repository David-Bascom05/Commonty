// A database shown in a second page (docs/design/pages.md, Databases): a line whose
// words are a link to it, with `shown`: the view it was last looked at in there, or
// nothing yet. A version without it shows the link and keeps the property; words typed
// into the line there make it a line again
use super::*;

pub(super) const SHOWN: &str = "shown";

pub(super) fn may(view: &str) -> bool { view.len() <= 64 && view.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') }

/// The database, and the view, if the line is one
pub(super) fn of(b: &Block) -> Option<(String, String)> {
    if b.kind != "text" || table::is(b) || button::of(b).is_some() { return None; }
    let view = b.props.get(SHOWN)?.as_str().filter(|v| may(v))?;
    let to = |s: &Span| s.marks.get(links::LINK).and_then(|x| x.as_str()).filter(|x| unhex(x).is_some()).map(String::from);
    let db = to(b.text.first()?)?;
    b.text.iter().all(|s| to(s).as_deref() == Some(&db) || s.text.trim().is_empty()).then(|| (db, view.to_string()))
}
