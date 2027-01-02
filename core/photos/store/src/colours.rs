//! The editor's colours (photos.md, Editing): the ones used lately and the
//! ones the person saved, with their names. One small record for the account,
//! `photos/colours`; what two devices change apart is joined, never lost.
use crate::Blobs;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const NAME: &str = "photos/colours";
/// How many of the colours used lately are kept, and how many saved ones.
pub const RECENT: usize = 12;
pub const SAVED: usize = 100;
const LONGEST_NAME: usize = 60;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Colours {
    // "#RRGGBBAA", the last used first
    #[serde(default)]
    pub recent: Vec<String>,
    // in the order they were saved, each colour once
    #[serde(default)]
    pub saved: Vec<Saved>,
    // what a later version keeps here
    #[serde(flatten)]
    other: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    pub color: String,
    #[serde(flatten)]
    other: Map<String, Value>,
}

/// One change the person made; the stored record is read anew for each.
pub enum Change<'a> {
    Used(&'a str),
    /// Saved, or a saved one's name changed.
    Save { color: &'a str, name: &'a str },
    Forget(&'a str),
}

pub fn read(b: &dyn Blobs) -> Colours {
    b.get(NAME).ok().and_then(|x| serde_json::from_slice(&x).ok()).unwrap_or_default()
}

pub fn change(b: &dyn Blobs, what: &Change) -> Result<Colours, String> {
    let wrote = b.update(NAME, join, &mut |now| {
        let mut c: Colours = match now {
            Some(x) => serde_json::from_slice(x).map_err(|_| "the saved colours do not read, so they are left as they are")?,
            None => Colours::default(),
        };
        match what {
            Change::Used(color) => {
                let color = checked(color)?;
                if c.recent.first() == Some(&color) { return Ok(None); }
                c.recent.retain(|r| *r != color);
                c.recent.insert(0, color);
                c.recent.truncate(RECENT);
            }
            Change::Save { color, name } => {
                let (color, name) = (checked(color)?, name.trim());
                if name.is_empty() || name.chars().count() > LONGEST_NAME { return Err("a colour's name is 1 to 60 letters".into()); }
                let full = c.saved.len() >= SAVED;
                match c.saved.iter_mut().find(|s| s.color == color) {
                    Some(s) => s.name = name.into(),
                    None if full => return Err(format!("{SAVED} colours are saved already; remove one first")),
                    None => c.saved.push(Saved { name: name.into(), color, other: Map::new() }),
                }
            }
            Change::Forget(color) => {
                let color = checked(color)?;
                c.saved.retain(|s| s.color != color);
            }
        }
        serde_json::to_vec(&c).map(Some).map_err(|e| e.to_string())
    })?;
    Ok(wrote.and_then(|x| serde_json::from_slice(&x).ok()).unwrap_or_else(|| read(b)))
}

fn checked(color: &str) -> Result<String, String> {
    let ok = color.len() == 9 && color.starts_with('#') && color[1..].bytes().all(|c| c.is_ascii_hexdigit());
    if ok { Ok(color.to_ascii_uppercase()) } else { Err("not a colour".into()) }
}

/// Two devices' copies: a colour either saved is there, one either removed is
/// not, a new name counts over the old one. The same whichever way round.
fn join(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let read = |x: &[u8]| serde_json::from_slice::<Colours>(x).ok();
    let (a, b) = (read(a)?, read(b)?);
    let was = base.and_then(read).unwrap_or_default();
    // one order, whichever way round
    let text = |c: &Colours| serde_json::to_string(c).unwrap_or_default();
    let (first, second) = if text(&a) >= text(&b) { (a, b) } else { (b, a) };
    fn of<'a>(c: &'a Colours, color: &str) -> Option<&'a Saved> { c.saved.iter().find(|s| s.color == color) }
    let mut saved = Vec::new();
    for s in first.saved.iter().chain(second.saved.iter().filter(|s| of(&first, &s.color).is_none())) {
        match (of(&first, &s.color), of(&second, &s.color), of(&was, &s.color)) {
            (Some(x), Some(y), old) => saved.push(if old == Some(x) { y.clone() } else { x.clone() }),
            // on one side only: new there, or removed by the other
            (_, _, old) => if old.is_none() { saved.push(s.clone()) },
        }
    }
    let mut recent: Vec<String> = Vec::new();
    // what is new on either side came last
    let new = |c: &Colours| c.recent.iter().filter(|r| !was.recent.contains(r)).cloned().collect::<Vec<_>>();
    for r in new(&first).into_iter().chain(new(&second)).chain(first.recent.iter().cloned()).chain(second.recent.iter().cloned()) {
        if !recent.contains(&r) { recent.push(r); }
    }
    recent.truncate(RECENT);
    let mut other = second.other;
    other.extend(first.other);
    serde_json::to_vec(&Colours { recent, saved, other }).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colours(recent: &[&str], saved: &[(&str, &str)]) -> Vec<u8> {
        let saved = saved.iter().map(|(n, c)| Saved { name: n.to_string(), color: c.to_string(), other: Map::new() }).collect();
        serde_json::to_vec(&Colours { recent: recent.iter().map(|r| r.to_string()).collect(), saved, other: Map::new() }).unwrap()
    }
    const RED: &str = "#FF0000FF";
    const SEA: &str = "#1D5C42FF";
    const SKY: &str = "#1D447080";

    #[test]
    fn what_two_devices_did_apart_is_joined_the_same_either_way_round() {
        let base = colours(&[RED], &[("Red", RED), ("Sea", SEA)]);
        // one removes red and names the sea; the other saves the sky
        let a = colours(&[SEA, RED], &[("Lake", SEA)]);
        let b = colours(&[SKY, RED], &[("Red", RED), ("Sea", SEA), ("Sky", SKY)]);
        let ab = join(Some(&base), &a, &b).unwrap();
        assert_eq!(ab, join(Some(&base), &b, &a).unwrap());
        let c: Colours = serde_json::from_slice(&ab).unwrap();
        let mut names: Vec<&str> = c.saved.iter().map(|s| s.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["Lake", "Sky"]);
        assert_eq!((c.recent.len(), c.recent[2].as_str()), (3, RED));
    }

    #[test]
    fn a_later_versions_fields_are_kept_and_nonsense_is_no_record() {
        let a = br##"{"recent":[],"saved":[{"name":"Sea","color":"#1D5C42FF","pinned":true}],"grid":4}"##;
        let v: Value = serde_json::from_slice(&join(None, a, &colours(&[RED], &[])).unwrap()).unwrap();
        assert!(v["grid"] == 4 && v["saved"][0]["pinned"] == true && v["recent"][0] == RED, "{v}");
        assert!(join(None, a, b"[]").is_none());
    }

    #[test]
    fn only_colours_are_taken() {
        for bad in ["", "#FF0000", "red", "#GG0000FF", "#FF0000FFF", "FF0000FF0"] { assert!(checked(bad).is_err(), "{bad}"); }
        assert_eq!(checked("#ff0000ff").unwrap(), RED);
    }
}
