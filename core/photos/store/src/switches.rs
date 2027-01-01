//! What Photos does by itself, each with a switch (photos.md, Settings of
//! Photos). One small record for the account, `photos/switches`, so a switch
//! holds on every device. All are on until the person turns one off.
//!
//! A new one is a line in `SWITCHES` and what forgets its work
//! (app/photos/src/photos_switches.rs); the page draws the lines from here.
use crate::Blobs;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

const NAME: &str = "photos/switches";

pub struct Switch {
    pub key: &'static str,
    /// as the page names it: there is no other explanation
    pub name: &'static str,
    /// the one it is a part of: off with it
    pub of: Option<&'static str>,
    /// Photos does it in this version: until then the page has no line for it
    pub built: bool,
}
const fn line(key: &'static str, name: &'static str, built: bool) -> Switch { Switch { key, name, of: None, built } }
const fn part(of: &'static str, key: &'static str, name: &'static str, built: bool) -> Switch { Switch { key, name, of: Some(of), built } }

/// In the page's order, a part after what it is of.
pub const SWITCHES: &[Switch] = &[
    line("memories", "Memories", false),
    part("memories", "onThisDay", "On this day", false),
    part("memories", "trips", "Trips", false),
    part("memories", "events", "Events", false),
    part("memories", "bestOf", "Best of a month and a year", false),
    part("memories", "thenAndNow", "Then and now", false),
    line("looks", "Search by what is in photos", false),
    line("people", "People", true),
    line("text", "Text in photos", true),
    line("live", "Live Photos play by themselves", false),
    line("dates", "Check dates", false),
    line("similar", "Similar photos as one", false),
];
fn known(key: &str) -> Option<&'static Switch> { SWITCHES.iter().find(|s| s.key == key) }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Set {
    on: bool,
    // when the person set it: of two devices' the later holds
    at: i64,
    // what a later version keeps here
    #[serde(flatten)]
    other: Map<String, Value>,
}

/// The switches as the person set them. One never touched is on, and one of a
/// later version is kept as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Switches(BTreeMap<String, Set>);

impl Switches {
    /// Whether it is on, and what it is a part of too. Never for one this
    /// version does not know.
    pub fn on(&self, key: &str) -> bool {
        known(key).is_some_and(|s| self.own(key) && s.of.is_none_or(|of| self.on(of)))
    }
    /// As it stands itself, whatever it is a part of.
    pub fn own(&self, key: &str) -> bool { self.0.get(key).is_none_or(|s| s.on) }
}

/// An error where they cannot be read now: never taken for "all on", or what
/// the person turned off would begin again.
pub fn read(b: &dyn Blobs) -> Result<Switches, String> {
    b.update(NAME, join, &mut |_| Ok(None))?.map_or(Ok(Switches::default()), |x| of(&x))
}

pub fn set(b: &dyn Blobs, key: &str, on: bool, now: i64) -> Result<Switches, String> {
    known(key).ok_or("no such switch")?;
    let wrote = b.update(NAME, join, &mut |was| {
        let mut all = was.map_or(Ok(Switches::default()), of)?;
        if all.own(key) == on { return Ok(None); }
        let (at, other) = all.0.remove(key).map_or((i64::MIN, Map::new()), |s| (s.at, s.other));
        // after what it takes the place of, whatever that device's clock said
        all.0.insert(key.into(), Set { on, at: now.max(at.saturating_add(1)), other });
        serde_json::to_vec(&all).map(Some).map_err(|e| e.to_string())
    })?;
    wrote.map_or(Ok(Switches::default()), |x| of(&x))
}

fn of(x: &[u8]) -> Result<Switches, String> { serde_json::from_slice(x).map_err(|_| "Photos' switches do not read, so they are left as they are".into()) }

// Two devices' copies: a switch only one of them set since is as that one has
// it, one both set as the later did, and off where that does not tell. The same
// whichever way round
fn join(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let (mut a, b) = (of(a).ok()?, of(b).ok()?);
    let was = base.and_then(|x| of(x).ok()).unwrap_or_default();
    let weight = |s: &Set| (s.at, !s.on, serde_json::to_string(&s.other).unwrap_or_default());
    for (key, theirs) in b.0 {
        let take = a.0.get(&key).is_none_or(|mine| {
            let old = was.0.get(&key);
            if old == Some(mine) { true } else if old == Some(&theirs) { false } else { weight(&theirs) > weight(mine) }
        });
        if take { a.0.insert(key, theirs); }
    }
    serde_json::to_vec(&a).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Mem(Mutex<Option<Vec<u8>>>);
    impl Blobs for Mem {
        fn get(&self, _: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().clone().ok_or("not there".into()) }
        fn put(&self, _: &str, b: &[u8]) -> Result<(), String> { *self.0.lock().unwrap() = Some(b.to_vec()); Ok(()) }
        fn delete(&self, _: &str) -> Result<(), String> { *self.0.lock().unwrap() = None; Ok(()) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { Ok(self.0.lock().unwrap().iter().map(|b| (p.to_string(), b.len().to_string())).collect()) }
        fn age(&self) -> Option<i64> { Some(0) }
    }
    fn made(sets: &[(&str, bool, i64)]) -> Vec<u8> {
        serde_json::to_vec(&Switches(sets.iter().map(|(k, on, at)| (k.to_string(), Set { on: *on, at: *at, other: Map::new() })).collect())).unwrap()
    }
    fn joined(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Switches {
        let ab = join(base, a, b).unwrap();
        assert_eq!(ab, join(base, b, a).unwrap(), "the same whichever way round");
        of(&ab).unwrap()
    }

    #[test]
    fn all_are_on_at_first_and_a_part_goes_off_with_what_it_is_of() {
        let b = Mem::default();
        for s in SWITCHES {
            assert!(read(&b).unwrap().on(s.key), "{}", s.key);
            assert!(s.of.is_none_or(|of| known(of).is_some_and(|o| o.of.is_none())), "{}", s.key);
        }
        let off = set(&b, "memories", false, 100).unwrap();
        assert!(!off.on("memories") && !off.on("trips") && off.own("trips") && off.on("looks"));
        set(&b, "trips", false, 101).unwrap();
        let back = set(&b, "memories", true, 102).unwrap();
        assert!(back.on("events") && !back.on("trips"), "turned off itself, it stays off");
        assert_eq!(read(&b).unwrap(), back);
        assert!(set(&b, "no such", false, 1).is_err() && !back.on("no such"));
    }

    #[test]
    fn a_record_that_does_not_read_turns_nothing_on_and_is_left_as_it_is() {
        let b = Mem::default();
        b.put(NAME, b"[1]").unwrap();
        assert!(read(&b).is_err());
        assert!(set(&b, "memories", false, 1).is_err());
        assert_eq!(b.get(NAME).unwrap(), b"[1]");
    }

    #[test]
    fn what_two_devices_set_apart_is_joined() {
        let base = made(&[("looks", false, 5)]);
        // one turned Trips off, the other has Looks on again
        let j = joined(Some(&base), &made(&[("looks", false, 5), ("trips", false, 9)]), &made(&[("looks", true, 8)]));
        assert!(!j.on("trips") && j.on("looks"));
        // one clock is behind: what was set since still holds
        assert!(joined(Some(&base), &base, &made(&[("looks", true, 2)])).on("looks"));
        // both set it: the later, and off where the clocks say the same
        assert!(joined(None, &made(&[("looks", false, 5)]), &made(&[("looks", true, 6)])).on("looks"));
        assert!(!joined(None, &made(&[("looks", false, 6)]), &made(&[("looks", true, 6)])).on("looks"));
    }

    #[test]
    fn a_device_whose_clock_is_behind_still_turns_it_off() {
        let b = Mem::default();
        b.put(NAME, &made(&[("looks", true, 1000)])).unwrap();
        set(&b, "looks", false, 10).unwrap();
        assert!(!joined(None, &made(&[("looks", true, 1000)]), &b.get(NAME).unwrap()).on("looks"));
    }

    #[test]
    fn a_later_versions_switch_and_fields_are_kept() {
        let b = Mem::default();
        b.put(NAME, br##"{"faces":{"on":false,"at":3},"looks":{"on":false,"at":3,"why":"battery"}}"##).unwrap();
        set(&b, "looks", true, 9).unwrap();
        let v: Value = serde_json::from_slice(&b.get(NAME).unwrap()).unwrap();
        assert!(v["faces"]["on"] == false && v["looks"]["why"] == "battery" && v["looks"]["on"] == true, "{v}");
    }
}
