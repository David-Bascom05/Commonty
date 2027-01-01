//! What the person put away from memories for good, and which ones they saw
//! (photos.md, Memories: the spec): two small records for the account, so that
//! both hold on every device. Which memories there are is never kept: each
//! device makes them anew (photos-core's memories.rs).
use crate::Blobs;
use commonty_photos_core::memories::{Away, Memory};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

const AWAY: &str = "photos/memories-away";
const SEEN: &str = "photos/memories-seen";
// a memory seen this many days ago comes round anew
const AGAIN: i64 = 60;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Put {
    pub away: Away,
    /// when the person put it away
    pub at: i64,
    // what a later version keeps here
    #[serde(flatten)]
    other: Map<String, Value>,
}

/// What was put away, by its key. An error where it cannot be read, or where a
/// later version put away something this one does not know: no memory is shown
/// then, as it might be of that.
pub fn away(b: &dyn Blobs) -> Result<BTreeMap<String, Put>, String> {
    b.update(AWAY, join_away, &mut |_| Ok(None))?.map_or(Ok(BTreeMap::new()), |x| {
        serde_json::from_slice(&x).map_err(|_| "what was put away from memories does not read, or is a later version's".into())
    })
}

/// The same thing put away twice, on two devices too, is one.
pub fn key(a: &Away) -> String {
    match a {
        Away::Days { from, to } => format!("days:{from}:{to}"),
        Away::Place { lat, lon, km } => format!("place:{lat:.4}:{lon:.4}:{km:.1}"),
    }
}

pub fn put_away(b: &dyn Blobs, what: &Away, now: i64) -> Result<(), String> {
    let ok = match what {
        Away::Days { from, to } => from <= to,
        Away::Place { lat, lon, km } => lat.abs() <= 90.0 && lon.abs() <= 180.0 && (0.0..=100.0).contains(km),
    };
    if !ok { return Err("no such day or place".into()); }
    change(b, &|all| {
        let put = serde_json::to_value(Put { away: what.clone(), at: now, other: Map::new() }).map_err(|e| e.to_string())?;
        Ok(all.insert(key(what), put).is_none())
    })
}

/// Taken back: it may be in memories again.
pub fn take_back(b: &dyn Blobs, key: &str) -> Result<(), String> { change(b, &|all| Ok(all.remove(key).is_some())) }

type All = BTreeMap<String, Value>;
// what this version does not know of is kept as it is
fn change(b: &dyn Blobs, f: &dyn Fn(&mut All) -> Result<bool, String>) -> Result<(), String> {
    b.update(AWAY, join_away, &mut |was| {
        let mut all: All = was.map_or(Ok(All::new()), serde_json::from_slice).map_err(|_| "what was put away from memories does not read, so it is left as it is")?;
        if !f(&mut all)? { return Ok(None); }
        serde_json::to_vec(&all).map(Some).map_err(|e| e.to_string())
    }).map(drop)
}

// put away on either device, it is away; taken back on one, it is back only
// where the other did nothing with it since. The same whichever way round
fn join_away(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let read = |x: &[u8]| serde_json::from_slice::<All>(x).ok();
    let (mut a, mut b) = (read(a)?, read(b)?);
    let was = base.and_then(read).unwrap_or_default();
    a.retain(|k, v| b.contains_key(k) || was.get(k) != Some(v));
    b.retain(|k, v| a.contains_key(k) || was.get(k) != Some(v));
    for (k, v) in b {
        let text = |v: &Value| v.to_string();
        if a.get(&k).is_none_or(|mine| text(&v) > text(mine)) { a.insert(k, v); }
    }
    serde_json::to_vec(&a).ok()
}

/// Each memory seen lately, and the day it was, counted from 1970. None where
/// that cannot be read: seen twice is no harm.
pub fn seen(b: &dyn Blobs, today: i64) -> BTreeMap<String, i64> {
    let all: BTreeMap<String, i64> = b.get(SEEN).ok().and_then(|x| serde_json::from_slice(&x).ok()).unwrap_or_default();
    all.into_iter().filter(|(_, day)| today - day < AGAIN).collect()
}
pub fn saw(b: &dyn Blobs, memory: &str, today: i64) -> Result<(), String> {
    b.update(SEEN, join_seen, &mut |was| {
        let mut all: BTreeMap<String, i64> = was.and_then(|x| serde_json::from_slice(x).ok()).unwrap_or_default();
        if all.get(memory).is_some_and(|day| *day >= today) { return Ok(None); }
        all.retain(|_, day| today - *day < AGAIN);
        all.insert(memory.into(), today);
        serde_json::to_vec(&all).map(Some).map_err(|e| e.to_string())
    }).map(drop)
}
fn join_seen(_: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let read = |x: &[u8]| serde_json::from_slice::<BTreeMap<String, i64>>(x).ok();
    let mut all = read(a)?;
    for (k, day) in read(b)? { let d = all.entry(k).or_insert(day); *d = day.max(*d); }
    serde_json::to_vec(&all).ok()
}
/// The ones not seen yet first, each in the order they were.
pub fn unseen_first(all: &mut [Memory], seen: &BTreeMap<String, i64>) { all.sort_by_key(|m| seen.contains_key(&m.key)); }

/// Memories were turned off: which ones were seen goes. What the person put
/// away stays away, should they turn them on again.
pub fn forget(b: &dyn Blobs) -> Result<(), String> {
    // one that is not there is not written for it
    if b.list(SEEN)?.iter().any(|(n, _)| n == SEEN) { b.delete(SEEN)?; }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);
    impl Blobs for Mem {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(n).cloned().ok_or("not there".into()) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.lock().unwrap().insert(n.into(), b.to_vec()); Ok(()) }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.lock().unwrap().remove(n); Ok(()) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { Ok(self.0.lock().unwrap().iter().filter(|(n, _)| n.starts_with(p)).map(|(n, b)| (n.clone(), b.len().to_string())).collect()) }
        fn age(&self) -> Option<i64> { Some(0) }
    }
    const DAY: Away = Away::Days { from: 100, to: 100 };
    const PLACE: Away = Away::Place { lat: 41.89, lon: 12.49, km: 5.0 };
    fn with(b: &Mem) -> Vec<u8> { b.get(AWAY).unwrap() }
    fn both(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Vec<String> {
        let ab = join_away(base, a, b).unwrap();
        assert_eq!(ab, join_away(base, b, a).unwrap(), "the same whichever way round");
        serde_json::from_slice::<All>(&ab).unwrap().into_keys().collect()
    }

    #[test]
    fn put_away_once_and_taken_back() {
        let b = Mem::default();
        assert!(away(&b).unwrap().is_empty());
        put_away(&b, &DAY, 5).unwrap();
        put_away(&b, &PLACE, 6).unwrap();
        put_away(&b, &DAY, 7).unwrap();
        let all = away(&b).unwrap();
        assert!(all.len() == 2 && all[&key(&PLACE)].away == PLACE);
        take_back(&b, &key(&DAY)).unwrap();
        assert_eq!(away(&b).unwrap().into_keys().collect::<Vec<_>>(), [key(&PLACE)]);
        for bad in [Away::Days { from: 2, to: 1 }, Away::Place { lat: 91.0, lon: 0.0, km: 1.0 }, Away::Place { lat: f64::NAN, lon: 0.0, km: 1.0 }, Away::Place { lat: 0.0, lon: 0.0, km: 5000.0 }] {
            assert!(put_away(&b, &bad, 1).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn put_away_on_two_devices_apart_both_stay_away() {
        let (one, two) = (Mem::default(), Mem::default());
        put_away(&one, &DAY, 5).unwrap();
        let base = with(&one);
        two.put(AWAY, &base).unwrap();
        put_away(&one, &PLACE, 6).unwrap();
        // the other took the day back: that holds, and so does the place
        take_back(&two, &key(&DAY)).unwrap();
        assert_eq!(both(Some(&base), &with(&one), &with(&two)), [key(&PLACE)]);
        // taken back on one while the other put it away again: it stays away
        take_back(&one, &key(&DAY)).unwrap();
        put_away(&one, &DAY, 9).unwrap();
        assert!(both(Some(&base), &with(&one), &with(&two)).contains(&key(&DAY)));
        // with nothing known of before, nothing comes back
        assert!(both(None, &base, &with(&two)).contains(&key(&DAY)));
    }

    #[test]
    fn what_a_later_version_put_away_is_kept_and_no_memory_is_shown_meanwhile() {
        let b = Mem::default();
        b.put(AWAY, br#"{"person:7":{"away":{"kind":"person","who":"7"},"at":3}}"#).unwrap();
        assert!(away(&b).is_err());
        put_away(&b, &DAY, 5).unwrap();
        let all: All = serde_json::from_slice(&with(&b)).unwrap();
        assert!(all.len() == 2 && all["person:7"]["away"]["who"] == "7");
        b.put(AWAY, b"[]").unwrap();
        assert!(away(&b).is_err() && put_away(&b, &DAY, 5).is_err() && with(&b) == b"[]");
    }

    #[test]
    fn seen_on_one_device_is_seen_on_all_and_forgotten_in_time() {
        let (one, two) = (Mem::default(), Mem::default());
        saw(&one, "trips:a", 100).unwrap();
        saw(&two, "events:b", 101).unwrap();
        let all = join_seen(None, &one.get(SEEN).unwrap(), &two.get(SEEN).unwrap()).unwrap();
        one.put(SEEN, &all).unwrap();
        assert_eq!(seen(&one, 101).len(), 2);
        assert_eq!(seen(&one, 160).into_keys().collect::<Vec<_>>(), ["events:b"]);
        put_away(&one, &DAY, 1).unwrap();
        forget(&one).unwrap();
        forget(&one).unwrap();
        assert!(seen(&one, 101).is_empty() && away(&one).unwrap().len() == 1, "turned off, what is away stays away");
    }
}
