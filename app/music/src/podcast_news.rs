//! New episodes of the podcasts a person follows, for Home
//! (docs/design/music.md, Podcasts): drawn from what the last look left on the
//! device, sealed, and each feed asked behind it when that is some hours old.
//! A feed that does not answer keeps what it had and is asked at a visit ten
//! minutes later; nothing says so on the page. A box never learns what is followed.
use crate::catalogue::shelf::Shelf;
use crate::music_podcast::{read, Feeds};
use commonty_music_core::podcast::newest_first;
use commonty_music_store::mine::Played;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// A feed is asked again when what is here is this old.
const OLD: u64 = 3 * 3600;
/// One that did not answer, or that is being asked, is left alone this long.
const AGAIN: u64 = 600;
/// What counts as new, and how much of it Home shows.
const NEW: i64 = 30 * 24 * 3600;
const MOST_OF_ONE: usize = 3;
const MOST: usize = 20;

/// A podcast as it was last read: enough for Home.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Seen { feed: String, title: String, image: Option<String>, at: u64, episodes: Vec<Episode> }
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Episode { id: String, title: String, published: i64, seconds: Option<u64> }

/// A podcast the person follows, with how far they got in its episodes.
pub(crate) type Followed = (String, BTreeMap<String, Played>);

fn is_old(seen: &[Seen], feed: &str, now: u64) -> bool { seen.iter().find(|s| s.feed == feed).is_none_or(|s| now.saturating_sub(s.at) > OLD) }

/// Home's row, the newest first, without what was heard to its end; and
/// whether a feed is worth asking (`refresh`).
pub(crate) fn home(shelf: &Shelf, followed: &[Followed], now: u64) -> (Vec<Value>, bool) {
    let seen = shelf.podcasts();
    let mut all: Vec<(&Seen, &Episode, Option<&Played>)> = followed.iter().filter_map(|(feed, played)| Some((seen.iter().find(|s| s.feed == *feed)?, played)))
        .flat_map(|(s, played)| s.episodes.iter().map(move |e| (s, e, played.get(&e.id))).filter(|(_, e, p)| now as i64 - e.published < NEW && !p.is_some_and(|p| p.done)).take(MOST_OF_ONE)).collect();
    all.sort_by_key(|(_, e, _)| std::cmp::Reverse(e.published));
    let row = all.into_iter().take(MOST).map(|(s, e, p)| json!({ "feed": s.feed, "show": s.title, "image": s.image, "id": e.id, "title": e.title, "published": e.published, "seconds": e.seconds, "ms": p.map(|p| p.ms) })).collect();
    (row, followed.iter().any(|(feed, _)| is_old(&seen, feed, now) && !shelf.feed_asked(feed, now, AGAIN)))
}

/// Each feed that is old asked for, one after the other; `told` after one that has something else than before.
pub(crate) fn refresh(shelf: &Shelf, feeds: &dyn Feeds, followed: &[String], now: u64, still: &dyn Fn() -> bool, told: &dyn Fn()) {
    for feed in followed.iter().filter(|f| is_old(&shelf.podcasts(), f, now)) {
        if !still() { return; }
        // the page drawn anew for one feed's news begins no second round for the others
        if !shelf.ask_feed(feed, now, AGAIN) { continue; }
        let Ok(mut show) = read(feeds, feed) else { continue };
        if !still() { return; }
        newest_first(&mut show);
        // a date to come, as some feeds have, is not news for ever
        let episodes = show.episodes.iter().filter_map(|e| Some(Episode { id: e.id.clone(), title: e.title.clone(), published: e.published.filter(|p| *p <= now as i64 + 24 * 3600)?, seconds: e.seconds })).take(MOST).collect();
        if shelf.podcast_seen(Seen { feed: feed.clone(), title: show.title, image: show.image, at: now, episodes }, followed) { told(); }
    }
}

impl Seen {
    pub(crate) fn feed(&self) -> &str { &self.feed }
    pub(crate) fn news(&self) -> Vec<&str> { self.episodes.iter().map(|e| e.id.as_str()).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct Table { feeds: BTreeMap<String, String>, asked: RefCell<Vec<String>> }
    impl Feeds for Table {
        fn text(&self, url: &str) -> Result<String, String> { self.asked.borrow_mut().push(url.into()); self.feeds.get(url).cloned().ok_or_else(|| "nobody answers".into()) }
    }
    // 2025-06-10 04:00 UTC and days before it
    const T: u64 = 1_749_528_000;
    fn feed(name: &str, days: &[(&str, u32, &str)]) -> String {
        format!("<rss><channel><title>{name}</title>{}</channel></rss>", days.iter().map(|(id, day, month)| format!("<item><guid>{id}</guid><title>{id}</title><pubDate>Tue, {day} {month} 2025 04:00:00 GMT</pubDate><enclosure url=\"https://{name}.test/{id}.mp3\"/></item>")).collect::<String>())
    }

    #[test]
    fn home_has_the_new_episodes_of_what_is_followed_and_a_feed_is_asked_every_few_hours() {
        let shelf = crate::catalogue::shelf::tests::alone();
        let mut t = Table { feeds: BTreeMap::from([("a".into(), feed("a", &[("a1", 9, "Jun"), ("a2", 8, "Jun"), ("a3", 7, "Jun"), ("a4", 6, "Jun")])), ("b".into(), feed("b", &[("b1", 10, "Jun"), ("old", 1, "Mar"), ("tocome", 1, "Dec")]))]), asked: RefCell::default() };
        let (all, told) = (["a", "b", "gone"].map(String::from), Cell::new(0));
        let heard = |ids: &[&str]| -> Vec<Followed> { all.iter().map(|f| (f.clone(), ids.iter().map(|i| (i.to_string(), Played { ms: 5, done: *i != "a2", at: 1 })).collect())).collect() };
        let titles = |v: &[Value]| v.iter().map(|e| e["title"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let look = |t: &Table, now| refresh(&shelf, t, &all, now, &|| true, &|| told.set(told.get() + 1));
        assert_eq!(home(&shelf, &heard(&[]), T), (vec![], true), "drawing asks nobody");
        look(&t, T);
        assert_eq!((t.asked.borrow().len(), told.get()), (3, 2));
        assert_eq!(titles(&home(&shelf, &heard(&[]), T).0), ["b1", "a1", "a2", "a3"], "three of one podcast, the newest first");
        assert_eq!(titles(&home(&shelf, &heard(&["a1", "a2"]), T).0), ["b1", "a2", "a3", "a4"], "heard to its end: not there; begun: there");
        assert_eq!(titles(&home(&shelf, &heard(&[])[1..], T).0), ["b1"], "not followed any more");
        // the page drawn again at once asks nobody, not even the one that did not answer
        assert!(!home(&shelf, &heard(&[]), T + 60).1);
        look(&t, T + 60);
        assert_eq!(t.asked.borrow().len(), 3);
        // within the hours only that one is asked; then all, and it is told only what is new
        assert!(home(&shelf, &heard(&[]), T + AGAIN).1);
        look(&t, T + AGAIN);
        assert_eq!((t.asked.borrow().len(), told.get()), (4, 2));
        t.feeds.insert("a".into(), feed("a", &[("a0", 10, "Jun")]));
        look(&t, T + OLD + 1);
        assert_eq!((t.asked.borrow().len(), told.get()), (7, 3));
        assert_eq!(titles(&home(&shelf, &heard(&[]), T).0), ["a0", "b1"]);
        refresh(&shelf, &t, &all, T + 9 * OLD, &|| false, &|| panic!("locked"));
        assert_eq!(t.asked.borrow().len(), 7);
    }
}
