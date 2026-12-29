//! What a person made of each label (docs/design/email.md, Labels): its colour
//! and its place in the column. Kept in a synced file of its own beside the
//! list; the messages have a label's name and nothing else, so an older app
//! shows the labels as before.
use crate::{arrived, folders, lists, records};
use commonty_app_device::device::Device;
use commonty_mail::index::{Entry, STARRED};
use commonty_storage::merged::Mergeable;
use serde::{Deserialize, Serialize};
use std::cmp::max_by_key;
use std::collections::BTreeMap;

pub const LABELS: &str = commonty_app_device::reads::MAIL_LABELS;

/// The window's names for them (mail.css); a label with none is grey
const COLOURS: &[&str] = &["red", "amber", "green", "teal", "blue", "plum", "pink"];
const MOST: usize = 1000;
/// between two places, for labels put there later: so a move changes the
/// place of that one label, and two devices each moving one both have moved it
const GAP: i64 = 1 << 32;

/// Something a person set, and when, in seconds: 0 where the app did
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Set<T> {
    is: Option<T>,
    at: u64,
}

impl<T: Clone + Default + Ord> Set<T> {
    // what one side changed is taken; of two changes the later, and one that
    // takes the colour away gives way to one that gives another
    fn joined(base: &Set<T>, a: &Set<T>, b: &Set<T>) -> Set<T> {
        if a == base { b } else if b == base { a } else { max_by_key(a, b, |s| (s.is.is_some(), s.at, s.is.clone())) }.clone()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Look {
    #[serde(default)]
    colour: Set<String>,
    #[serde(default)]
    place: Set<i64>,
}

/// By name. One whose last message is gone stays, for when it is used again
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Labels {
    labels: BTreeMap<String, Look>,
}

impl Mergeable for Labels {
    fn decode(b: &[u8]) -> Option<Labels> {
        serde_json::from_slice(b).ok()
    }
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
    fn merge(base: Option<&Labels>, a: &Labels, b: &Labels) -> Labels {
        let none = Look::default();
        let of = |l: Option<&Labels>, name: &String| l.and_then(|l| l.labels.get(name)).unwrap_or(&none).clone();
        let one = |name: &String| {
            let (was, x, y) = (of(base, name), of(Some(a), name), of(Some(b), name));
            (name.clone(), Look { colour: Set::joined(&was.colour, &x.colour, &y.colour), place: Set::joined(&was.place, &x.place, &y.place) })
        };
        Labels { labels: a.labels.keys().chain(b.labels.keys()).map(one).collect() }
    }
}

impl Labels {
    fn place(&self, name: &str) -> Option<i64> {
        self.labels.get(name).and_then(|l| l.place.is)
    }

    /// As the person put them, and those never moved after them, by name. A
    /// star is no label to pick
    pub(crate) fn ordered(&self, mut names: Vec<String>) -> Vec<String> {
        names.retain(|n| n != STARRED);
        names.sort_by_cached_key(|n| (self.place(n).is_none(), self.place(n), n.clone()));
        names
    }

    /// The colours of these
    pub(crate) fn colours(&self, names: &[String]) -> BTreeMap<String, String> {
        names.iter().filter_map(|n| Some((n.clone(), self.labels.get(n)?.colour.is.clone()?))).collect()
    }

    // `label` before another, or last, among `names`
    fn put(&mut self, names: Vec<String>, label: &str, before: Option<&str>, now: u64) {
        let mut others = self.ordered(names);
        // (`label` too: so two devices that first move one number them alike)
        let mut last = None;
        for n in &others {
            let place = self.place(n).unwrap_or_else(|| last.map_or(0, |l: i64| l.saturating_add(GAP)));
            self.labels.entry(n.clone()).or_default().place.is = Some(place);
            last = Some(place);
        }
        others.retain(|n| n != label);
        let i = before.and_then(|b| others.iter().position(|n| n == b)).unwrap_or(others.len());
        let above = i.checked_sub(1).and_then(|i| self.place(&others[i]));
        let below = others.get(i).and_then(|n| self.place(n));
        let between = match (above, below) {
            (Some(a), Some(b)) => (b.saturating_sub(a) > 1).then(|| a + (b - a) / 2),
            (Some(a), None) => a.checked_add(GAP),
            (None, Some(b)) => b.checked_sub(GAP),
            (None, None) => Some(0),
        };
        if let Some(place) = between {
            self.labels.entry(label.into()).or_default().place = Set { is: Some(place), at: now };
            return;
        }
        // no room between those two: all are placed anew
        others.insert(i, label.into());
        for (n, place) in others.into_iter().zip((0..).step_by(GAP as usize)) {
            self.labels.entry(n).or_default().place = Set { is: Some(place), at: now };
        }
    }
}

fn update(d: &Device, change: impl FnOnce(&mut Labels, bool) -> Result<(), String>) -> Result<(), String> {
    records::update_seen(d, LABELS, |was: Option<&Labels>, read| {
        let mut now = was.cloned().unwrap_or_default();
        change(&mut now, read)?;
        if now.labels.len() > MOST {
            return Err(format!("at most {MOST} labels have a colour or a place"));
        }
        Ok((Some(&now) != was).then_some(now))
    })
}

pub(crate) fn colour(d: &Device, label: &str, colour: Option<&str>) -> Result<(), String> {
    if colour.is_some_and(|c| !COLOURS.contains(&c)) {
        return Err("no such colour".into());
    }
    let there = in_use(d)?;
    if !there.iter().any(|l| l == label) {
        return Err("no such label".into());
    }
    update(d, |l, read| {
        let now = &mut l.labels.entry(label.into()).or_default().colour;
        // where both sides are not known, none gives way to a colour (`joined`)
        if !read && colour.is_none() && now.is.is_none() {
            return Err(records::UNREAD.into());
        }
        *now = Set { is: colour.map(Into::into), at: records::now() };
        Ok(())
    })
}

pub(crate) fn put(d: &Device, label: &str, before: Option<&str>) -> Result<(), String> {
    let there = in_use(d)?;
    if [Some(label), before].into_iter().flatten().any(|n| !there.iter().any(|l| l == n)) {
        return Err("no such label".into());
    }
    if before == Some(label) {
        return Ok(());
    }
    update(d, |l, _| {
        l.put(there, label, before, records::now());
        Ok(())
    })
}

/// Whether a message shows a star: it has one, or another of its conversation
pub(crate) fn starred(e: &Entry, whole: &[&Entry]) -> bool {
    e.starred() || whole.iter().any(|m| m.starred())
}

/// A star on each of these, or off them; one of several that is gone meanwhile
/// is passed over
pub(crate) fn star(d: &Device, ids: &[String], on: bool) -> Result<(), String> {
    arrived::settled(d, ids);
    lists::change(d, |index| {
        let mut any = false;
        for id in ids {
            let Some(e) = index.get_mut(id) else { continue };
            any = true;
            e.labels.retain(|l| l != STARRED);
            if on {
                e.labels.push(STARRED.into());
            }
        }
        any.then_some(()).ok_or_else(|| "no such message".into())
    })
}

fn in_use(d: &Device) -> Result<Vec<String>, String> {
    let folders = folders::settled(d).names();
    let (index, _) = lists::here(d, &crate::mail::last_list(d, &d.account_key()?))?;
    let all = index.all();
    Ok(d.with_client(|c| Ok(lists::labels(c, &all)))?.into_iter().filter(|l| !folders.contains(l) && l != STARRED).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(s: &str) -> Vec<String> {
        s.split(' ').map(Into::into).collect()
    }

    fn coloured(l: &Labels, name: &str, colour: Option<&str>, at: u64) -> Labels {
        let mut l = l.clone();
        l.labels.entry(name.into()).or_default().colour = Set { is: colour.map(Into::into), at };
        l
    }

    fn moved(l: &Labels, label: &str, before: Option<&str>, at: u64) -> Labels {
        let mut l = l.clone();
        l.put(names("a b c d"), label, before, at);
        l
    }

    fn both_ways(base: Option<&Labels>, a: &Labels, b: &Labels) -> Labels {
        let one = Labels::merge(base, a, b);
        assert_eq!(one, Labels::merge(base, b, a));
        one
    }

    #[test]
    fn two_devices_keep_each_others_colours_and_places() {
        let none = Labels::default();
        // from nothing: each its own label, and each its own move
        let (x, y) = (coloured(&none, "a", Some("red"), 5), coloured(&none, "b", Some("blue"), 3));
        assert_eq!(both_ways(None, &x, &y).colours(&names("a b")).into_values().collect::<Vec<_>>(), ["red", "blue"]);
        let (x, y) = (moved(&none, "d", Some("a"), 5), moved(&none, "a", Some("c"), 6));
        assert_eq!(x.ordered(names("a b c d")), names("d a b c"));
        assert_eq!(y.ordered(names("a b c d")), names("b a c d"));
        assert_eq!(both_ways(None, &x, &y).ordered(names("a b c d")), names("d b a c"));
        // a colour on one and a move on the other, of the same label
        let base = coloured(&x, "a", Some("red"), 7);
        let j = both_ways(Some(&base), &coloured(&base, "a", Some("teal"), 8), &moved(&base, "a", None, 8));
        assert_eq!((j.colours(&names("a"))["a"].as_str(), j.ordered(names("a b c d"))), ("teal", names("d b c a")));
        // the same thing on both: the later; a colour before none
        let j = both_ways(Some(&base), &coloured(&base, "a", Some("teal"), 8), &coloured(&base, "a", Some("plum"), 9));
        assert_eq!(j.colours(&names("a"))["a"], "plum");
        let j = both_ways(Some(&base), &coloured(&base, "a", Some("teal"), 8), &coloured(&base, "a", None, 9));
        assert_eq!(j.colours(&names("a"))["a"], "teal");
        // taken away on one, and the other did nothing: it is away
        assert!(both_ways(Some(&base), &base, &coloured(&base, "a", None, 9)).colours(&names("a")).is_empty());
    }

    #[test]
    fn a_label_goes_where_it_is_put_however_often() {
        let mut l = Labels::default();
        let mut want = names("a b c d");
        for n in 0..200usize {
            let label = want.remove(n * 7 % 4);
            let i = if n < 100 { 1 } else { n % 4 };
            l.put(names("a b c d"), &label, want.get(i).map(String::as_str), n as u64);
            want.insert(i.min(want.len()), label);
            assert_eq!(l.ordered(names("a b c d")), want, "{n}");
        }
        // a new one comes last, by name
        assert_eq!(l.ordered([want.clone(), names("z aa")].concat()), [want, names("aa z")].concat());
    }
}
