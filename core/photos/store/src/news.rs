//! What others did in an album, gathered until it is worth one notice
//! (docs/design/photos-shared-albums.md, News). Kept by each device for itself, sealed: a
//! device that lost it says nothing of what was there before.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// So long nothing more must come before it is said, in seconds
pub const QUIET: i64 = 2 * 60;
/// but never later than this after the first of it
pub const LATEST: i64 = 15 * 60;
/// and so long after the last notice of the same album
pub const APART: i64 = 60 * 60;
const MOST_TEXT: usize = 120;
const MOST_GONE: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum What { Photo, Comment }

/// One thing somebody else did in the album
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// who, as they are called here
    pub by: String,
    pub what: What,
    /// a comment's words
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
}

/// A photo's or a comment's short name: enough to tell those of one album
/// apart
pub fn mark(what: What, id: &str) -> String {
    let h = blake3::hash(format!("{}{id}", if what == What::Photo { "p/" } else { "c/" }).as_bytes());
    hex::encode(&h.as_bytes()[..6])
}

/// An album's news on this device
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct News {
    // what was there and needs no word any more; None until the album is
    // first read here, when nothing of what it has is news
    #[serde(default)]
    known: Option<BTreeSet<String>>,
    #[serde(default)]
    waits: BTreeMap<String, Item>,
    // when the first and the last of what waits came, and the last notice
    #[serde(default)]
    first: i64,
    #[serde(default)]
    last: i64,
    #[serde(default)]
    said: i64,
}

impl News {
    /// All that others have in the album now, by its mark
    pub fn heard(&mut self, now: i64, there: BTreeMap<String, Item>) {
        let Some(known) = &mut self.known else {
            self.known = Some(there.into_keys().collect());
            return;
        };
        // what does not read today is there again tomorrow, and no news then:
        // what is gone is forgotten only once it is most of what is known
        if known.len() > 2 * there.len() + MOST_GONE { known.retain(|m| there.contains_key(m)); }
        // taken out again: no word of it
        self.waits.retain(|m, _| there.contains_key(m));
        let before = self.waits.len();
        for (m, item) in there {
            if !known.contains(&m) { self.waits.entry(m).or_insert(item); }
        }
        if self.waits.len() > before {
            if before == 0 { self.first = now; }
            self.last = now;
        }
    }

    /// The person looked at the album: what waits is no news any more
    pub fn looked(&mut self) {
        if let Some(known) = &mut self.known { known.extend(std::mem::take(&mut self.waits).into_keys()); }
    }

    /// When what waits is to be said; None when nothing does
    pub fn due(&self, now: i64) -> Option<i64> {
        if self.waits.is_empty() { return None; }
        // a clock that was set back does not hold it up
        let past = |t: i64| if t > now { 0 } else { t };
        Some((past(self.last) + QUIET).min(past(self.first) + LATEST).max(past(self.said) + APART))
    }

    /// The notice of what waits, title and text, once it is due; it is said
    /// only once. `album`: what the album is called here
    pub fn say(&mut self, now: i64, album: &str) -> Option<(String, String)> {
        if self.due(now)? > now { return None; }
        let words = words(self.waits.values(), album);
        self.looked();
        self.said = now;
        words
    }
}

fn words<'a>(items: impl Iterator<Item = &'a Item>, album: &str) -> Option<(String, String)> {
    let (mut who, mut photos, mut comments) = (Vec::<&str>::new(), 0usize, Vec::<&str>::new());
    for i in items {
        if !who.contains(&i.by.as_str()) { who.push(&i.by); }
        if i.what == What::Photo { photos += 1 } else { comments.push(&i.text) }
    }
    who.sort_unstable();
    let people = match who[..] {
        [] => return None,
        [a] => a.to_string(),
        [a, b] => format!("{a} and {b}"),
        [a, ..] => format!("{a} and {} others", who.len() - 1),
    };
    let added = if photos == 1 { "a photo".to_string() } else { format!("{photos} photos") };
    let title = match (photos, comments.len()) {
        (0, _) => format!("{people} commented"),
        (_, 0) => format!("{people} added {added}"),
        _ if who.len() == 1 => format!("{people} added {added} and commented"),
        (_, n) => format!("{people}: {added} and {}", if n == 1 { "a comment".to_string() } else { format!("{n} comments") }),
    };
    // the words of a comment that is alone
    let text = match comments[..] {
        [one] if photos == 0 => format!("{album}: {}", one.chars().take(MOST_TEXT).collect::<String>()),
        _ => album.to_string(),
    };
    Some((title, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there(photos: &[(&str, &str)], comments: &[(&str, &str)]) -> BTreeMap<String, Item> {
        let photos = photos.iter().map(|(id, by)| (mark(What::Photo, id), Item { by: by.to_string(), what: What::Photo, text: String::new() }));
        let comments = comments.iter().map(|(text, by)| (mark(What::Comment, text), Item { by: by.to_string(), what: What::Comment, text: text.to_string() }));
        photos.chain(comments).collect()
    }
    fn begun() -> News { let mut n = News::default(); n.heard(0, there(&[], &[])); n }
    fn said(photos: &[(&str, &str)], comments: &[(&str, &str)]) -> (String, String) {
        let mut n = begun();
        n.heard(APART, there(photos, comments));
        n.say(APART + QUIET, "Lake").unwrap()
    }

    #[test]
    fn an_album_read_for_the_first_time_has_no_news() {
        let mut n = News::default();
        n.heard(5, there(&[("1", "Anna"), ("2", "Ben")], &[("hi", "Ben")]));
        assert_eq!(n.due(5), None);
    }

    #[test]
    fn photos_that_come_one_by_one_are_one_notice() {
        let mut n = begun();
        let t = APART;
        let ids: Vec<String> = (0..12).map(|i| i.to_string()).collect();
        for i in 1..=12 {
            n.heard(t + i as i64 * 30, there(&ids[..i].iter().map(|x| (x.as_str(), "Anna")).collect::<Vec<_>>(), &[]));
            assert_eq!(n.say(t + i as i64 * 30 + 29, "Lake"), None, "said while more came");
        }
        let all: Vec<_> = ids.iter().map(|x| (x.as_str(), "Anna")).collect();
        let end = t + 360 + QUIET;
        assert_eq!(n.say(end, "Lake"), Some(("Anna added 12 photos".into(), "Lake".into())));
        // each is said once, also when the album is read again
        n.heard(end + 1, there(&all, &[]));
        assert_eq!(n.due(end + 1), None);
        // and the next not within the hour
        n.heard(end + 2, there(&all, &[("lovely", "Ben")]));
        assert_eq!(n.say(end + APART - 1, "Lake"), None);
        assert_eq!(n.say(end + APART, "Lake"), Some(("Ben commented".into(), "Lake: lovely".into())));
    }

    #[test]
    fn what_never_stops_coming_is_said_all_the_same() {
        let mut n = begun();
        let ids: Vec<String> = (0..40).map(|i| i.to_string()).collect();
        let first = (1..=40).find(|i| {
            let now = APART + *i as i64 * 60;
            n.heard(now, there(&ids[..*i].iter().map(|x| (x.as_str(), "Anna")).collect::<Vec<_>>(), &[]));
            n.say(now, "Lake").is_some()
        });
        assert_eq!(first, Some(1 + (LATEST / 60) as usize));
    }

    #[test]
    fn what_was_looked_at_or_taken_back_is_not_said() {
        let mut n = begun();
        n.heard(APART, there(&[("1", "Anna")], &[("oops", "Ben")]));
        n.heard(APART + 1, there(&[("1", "Anna")], &[]));
        assert_eq!(n.clone().say(APART + LATEST, "Lake").unwrap().0, "Anna added a photo");
        n.looked();
        n.heard(APART + 2, there(&[("1", "Anna")], &[]));
        assert_eq!(n.due(APART + 2), None);
    }

    #[test]
    fn what_did_not_read_for_a_while_is_no_news_when_it_does() {
        let mut n = News::default();
        n.heard(0, there(&[("1", "Anna"), ("2", "Anna")], &[]));
        n.heard(1, there(&[("1", "Anna")], &[]));
        n.heard(2, there(&[("1", "Anna"), ("2", "Anna")], &[]));
        assert_eq!(n.due(2), None);
    }

    #[test]
    fn a_clock_set_back_holds_nothing_up_for_long() {
        let mut n = begun();
        n.heard(1_000_000, there(&[("1", "Anna")], &[]));
        n.say(1_000_000 + QUIET, "Lake").unwrap();
        n.heard(10_000, there(&[("1", "Anna"), ("2", "Anna")], &[]));
        assert!(n.say(10_000 + QUIET, "Lake").is_some());
    }

    #[test]
    fn the_words_name_who_and_what() {
        assert_eq!(said(&[("1", "Anna"), ("2", "Ben")], &[]).0, "Anna and Ben added 2 photos");
        assert_eq!(said(&[("1", "Anna")], &[("a", "Anna")]), ("Anna added a photo and commented".into(), "Lake".into()));
        assert_eq!(said(&[("1", "Anna"), ("2", "Cat")], &[("a", "Ben")]).0, "Anna and 2 others: 2 photos and a comment");
        assert_eq!(said(&[], &[("a", "Ben"), ("b", "Ben")]), ("Ben commented".into(), "Lake".into()));
        let long = "x".repeat(500);
        assert_eq!(said(&[], &[(&long, "Ben")]).1.len(), "Lake: ".len() + MOST_TEXT);
    }
}
