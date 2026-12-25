//! The person's own emoji (docs/design/app.md, Emoji): pictures with a name,
//! made once and used in every app. The list is one record of the account; each
//! picture is a file beside it. An app that uses one keeps its name in the text,
//! so what cannot draw the picture shows the name
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub const FILE: &str = ".commonty/emoji";
pub const PICTURES: &str = ".commonty/emoji-pictures/";
/// The window makes every picture this small before it sends it
pub const PICTURE_MOST: usize = 128 << 10;
pub const SIDE_MOST: u32 = 256;
pub const MOST: usize = 2000;
pub const NAME_MOST: usize = 32;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Emoji {
    pub name: String,
    /// who added it: a username
    pub by: String,
    /// when it got its name, in seconds
    pub at: u64,
    /// what a later version keeps here
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

/// The record, by the id of each picture
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct List {
    #[serde(default)]
    pub emoji: BTreeMap<String, Emoji>,
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

/// None if these bytes are not the record: never an empty one in its place
pub fn parse(bytes: &[u8]) -> Option<List> { serde_json::from_slice(bytes).ok() }

pub fn bytes(l: &List) -> Vec<u8> { serde_json::to_vec(l).unwrap_or_default() }

pub fn an_id(id: &str) -> bool { id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) }

pub fn picture_file(id: &str) -> Option<String> { an_id(id).then(|| format!("{PICTURES}{id}.png")) }

/// A name as it is kept, `party_cat`: what a person types between two colons
pub fn a_name(typed: &str) -> Result<String, &'static str> {
    let name = typed.trim().trim_matches(':').to_lowercase().split_whitespace().collect::<Vec<_>>().join("_");
    match name.chars().count() {
        0 | 1 => return Err("a name has two letters or more"),
        n if n > NAME_MOST => return Err("this name is too long"),
        _ => {}
    }
    if !name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') { return Err("a name has letters, numbers, - and _"); }
    Ok(name)
}

/// Whether these are a small PNG, the one kind the window sends
pub fn a_picture(b: &[u8]) -> bool {
    let side = |at: usize| b.get(at..at + 4).map_or(0, |s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]));
    b.len() <= PICTURE_MOST && b.starts_with(b"\x89PNG\r\n\x1a\n") && b.get(12..16) == Some(b"IHDR") && (1..=SIDE_MOST).contains(&side(16)) && (1..=SIDE_MOST).contains(&side(20))
}

// two sides of one thing made from `base`: the one that changed it. None is gone.
// Both changed it: what is there stands before what is gone, then by `pick`
fn one<T: Clone + PartialEq>(base: Option<&T>, a: Option<&T>, b: Option<&T>, pick: impl Fn(&T, &T) -> bool) -> Option<T> {
    if a == b || b == base { return a.cloned(); }
    if a == base { return b.cloned(); }
    match (a, b) {
        (Some(x), Some(y)) => Some(if pick(x, y) { x.clone() } else { y.clone() }),
        (x, y) => x.or(y).cloned(),
    }
}

/// Two devices' records made from `base` (none when not known), joined: the same
/// either way round. A name changed on both is the later one's
pub fn merge(base: Option<&List>, a: &List, b: &List) -> List {
    let mut out = List::default();
    for id in a.emoji.keys().chain(b.emoji.keys()) {
        let of = |l: &List| l.emoji.get(id).cloned();
        let rank = |e: &Emoji| (e.at, e.name.clone(), e.by.clone(), Value::Object(e.more.clone()).to_string());
        if let Some(e) = one(base.and_then(of).as_ref(), of(a).as_ref(), of(b).as_ref(), |x, y| rank(x) >= rank(y)) { out.emoji.insert(id.clone(), e); }
    }
    for k in a.more.keys().chain(b.more.keys()) {
        if let Some(v) = one(base.and_then(|l| l.more.get(k)), a.more.get(k), b.more.get(k), |x, y| { let (x, y) = (x.to_string(), y.to_string()); x >= y }) { out.more.insert(k.clone(), v); }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn list(of: &[(&str, &str, u64)]) -> List {
        List { emoji: of.iter().map(|(id, n, at)| (id.to_string(), Emoji { name: n.to_string(), by: "ann".into(), at: *at, more: Map::new() })).collect(), ..Default::default() }
    }

    #[test]
    fn a_name_is_what_stands_between_two_colons() {
        for (typed, name) in [(" Party Cat ", "party_cat"), (":ok:", "ok"), ("Größe-2", "größe-2")] { assert_eq!(a_name(typed).as_deref(), Ok(name)); }
        for bad in ["", "a", "::", "a:b", "<b>x</b>", "a/b", &"a".repeat(33)] { assert!(a_name(bad).is_err(), "{bad}"); }
    }

    #[test]
    fn only_a_small_png_is_a_picture() {
        let png = |w: u32, h: u32| [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &w.to_be_bytes(), &h.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
        assert!(a_picture(&png(128, 128)) && a_picture(&png(1, 256)));
        for bad in [png(0, 1), png(257, 1), png(1, 60_000), b"<svg/>".to_vec(), b"\x89PNG\r\n\x1a\n".to_vec(), vec![], [png(8, 8), vec![0; PICTURE_MOST]].concat()] { assert!(!a_picture(&bad)); }
        assert!(picture_file("../x").is_none() && picture_file(&"A".repeat(32)).is_none());
    }

    // every pair of states of one emoji, from a known and an unknown start
    #[test]
    fn two_devices_lists_are_joined_the_same_either_way() {
        let states: Vec<Option<(&str, u64)>> = vec![None, Some(("a", 1)), Some(("b", 2)), Some(("c", 2))];
        let l = |s: &Option<(&str, u64)>| list(&s.iter().map(|(n, at)| ("1", *n, *at)).collect::<Vec<_>>());
        for base in states.iter().map(Some).chain([None]) {
            for x in &states {
                for y in &states {
                    let (b, x_, y_) = (base.map(&l), l(x), l(y));
                    let m = merge(b.as_ref(), &x_, &y_);
                    assert_eq!(m, merge(b.as_ref(), &y_, &x_), "{base:?} {x:?} {y:?}");
                    assert_eq!(merge(b.as_ref(), &x_, &x_), x_);
                    if x == base.unwrap_or(&None) { assert_eq!(m, y_, "the side that changed it: {base:?} {x:?} {y:?}"); }
                    // gone only where a side took it away and the other left it alone
                    if m.emoji.is_empty() && (x.is_some() || y.is_some()) { assert!(base.is_some_and(|b| b == x || b == y)); }
                }
            }
        }
    }

    #[test]
    fn what_a_later_version_keeps_stays() {
        let kept = json!({ "emoji": { "1": { "name": "a", "by": "ann", "at": 1, "for": "family" } }, "packs": [1] });
        let l = parse(kept.to_string().as_bytes()).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&bytes(&merge(Some(&l), &l, &list(&[("1", "b", 2)])))).unwrap()["emoji"]["1"]["name"], "b");
        assert_eq!(serde_json::from_slice::<Value>(&bytes(&l)).unwrap(), kept);
        assert!(parse(b"[1]").is_none() && parse(b"").is_none() && parse(b"{\"emoji\":[]}").is_none());
    }
}
