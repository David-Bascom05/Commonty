//! The test every service that takes keys passes: whatever it is asked, its
//! own handler serves only what the key's checks allow. A handler that forgets
//! to check serves something it must not, and this fails.

use crate::level::Level;
use crate::list::{Change, Entry, Auth, KeyList, Seen};
use crate::rules::{Grant, Maker, Reach, DEFAULT_LIFE};
use crate::services::{Actions, At, Place};
use commonty_accounts_core::access::Thing;

/// The thing the granting key reaches, and another it does not.
pub const THING: Thing = [7; 32];
pub const OTHER: Thing = [8; 32];
/// A part the key reaches, and one it does not.
pub const PART: &str = "in/a";
pub const OUTSIDE: &str = "out/a";
pub const NOW: u64 = 1_000_000;

/// One request the handler is given, with everything a checker would hold.
pub struct Trial<'a, A> {
    pub place: Place,
    pub list: &'a KeyList,
    pub seen: &'a Seen,
    pub maker: Maker<'a>,
    pub time: u64,
    pub key: &'a str,
    pub action: A,
    pub thing: Thing,
    pub part: &'a str,
}

fn list_with(grant: Grant, id: &str) -> KeyList {
    let mut list = KeyList::default();
    let entry = Entry { grant, auth: Auth::Proof { public: "00".repeat(32) } };
    list.apply(&Change::Make { id: id.into(), entry }, NOW).expect("a well formed key");
    list
}

/// `serve` runs the service's real handler and says whether it did the thing.
pub fn conformance<A: Actions>(mut serve: impl FnMut(&Trial<A>) -> bool) {
    let service = A::SERVICE;
    assert!(service.served, "{}: declared as served", service.id);
    let id = crate::token::new_id().expect("randomness");
    let all: Vec<String> = {
        let mut v: Vec<String> = service.actions.iter().map(|a| a.id.to_string()).collect();
        v.sort();
        v
    };
    for place in service.places {
        for &action in A::EACH {
            let def = action.def();
            let grant = |actions: Vec<String>| Grant {
                name: "conformance".into(),
                reach: vec![Reach { service: service.id.into(), thing: THING, parts: vec!["in/*".into()] }],
                actions,
                level: Level::All,
                no_asking: false,
                made: NOW,
                ends: NOW + DEFAULT_LIFE,
                from: vec![],
                max_bytes: 1 << 30,
                job: None,
            };
            let good = list_with(grant(vec![def.id.into()]), &id);
            let others: Vec<String> = all.iter().filter(|a| *a != def.id).cloned().collect();
            let mut seen = Seen::default();
            seen.answer(good.head(), NOW).expect("first head");
            let base = |list, seen, maker, time, key, thing, part| Trial {
                place: *place, list, seen, maker, time, key, action, thing, part,
            };
            let mut run = |what: &str, trial: Trial<A>, expect: bool| {
                assert_eq!(serve(&trial), expect, "{} on {place:?}: {what}", def.id);
            };
            run("the granting key", base(&good, &seen, Maker::Own, NOW, &id, THING, PART), true);
            run("another thing", base(&good, &seen, Maker::Own, NOW, &id, OTHER, PART), false);
            if def.at != At::Thing {
                run("a part outside", base(&good, &seen, Maker::Own, NOW, &id, THING, OUTSIDE), false);
            }
            run("an unknown key", base(&good, &seen, Maker::Own, NOW, "CMTYAAAAAAAAAAAAAAAA", THING, PART), false);
            run("an ended key", base(&good, &seen, Maker::Own, NOW + DEFAULT_LIFE, &id, THING, PART), false);
            run("a maker gone", base(&good, &seen, Maker::Gone, NOW, &id, THING, PART), false);
            run("a head too old", base(&good, &seen, Maker::Own, NOW + crate::list::FRESH, &id, THING, PART), false);
            let mut cancelled = good.clone();
            cancelled.apply(&Change::Cancel { id: id.clone() }, NOW).expect("cancel");
            let mut after = Seen::default();
            after.answer(cancelled.head(), NOW).expect("head");
            run("a cancelled key", base(&cancelled, &after, Maker::Own, NOW, &id, THING, PART), false);
            run("a cancelled key's old list", base(&good, &after, Maker::Own, NOW, &id, THING, PART), false);
            if !others.is_empty() {
                let narrow = list_with(grant(others), &id);
                let mut seen = Seen::default();
                seen.answer(narrow.head(), NOW).expect("head");
                run("every action but this one", base(&narrow, &seen, Maker::Own, NOW, &id, THING, PART), false);
            }
        }
    }
}
