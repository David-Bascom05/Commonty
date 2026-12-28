//! The sites' tunnel (doors.rs) with a Cloudflare and boxes made up here: its
//! key changes when a box is taken out, and no visitor waits for it.
use commonty_control_worker::doors::{trusted, wanted, Did, Doors, Sites, Step, DOOR, DOORS};
use commonty_control_worker::engine::Engine;
use commonty_control_worker::fleet::{Joined, Lifecycle as Joining};
use commonty_control_worker::scheduler::{Lifecycle, Node};
use std::collections::{BTreeMap, BTreeSet};

fn key(i: u64) -> String {
    format!("{i:064x}")
}

fn a_box(e: &mut Engine, id: u64, owner: u64, capabilities: &[&str], seen: u64) {
    e.state.nodes.insert(id, serde_json::from_value::<Node>(serde_json::json!({
        "id": id, "epoch": 1, "key": key(id), "home": "", "architecture": "x86_64",
        "capabilities": capabilities,
        "capacity": { "cpu_millis": 1000, "memory_bytes": 1, "scratch_bytes": 1, "named": [] },
        "headroom": { "cpu_millis": 0, "memory_bytes": 0, "scratch_bytes": 0, "named": [] },
        "installed": {}, "release": "", "release_counter": 0, "lifecycle": "Active",
        "sequence": 0, "seen": seen, "admission_backoff": 0,
    })).unwrap());
    e.fleet.boxes.insert(key(id), Joined {
        owner_key: key(owner), record_digest: key(1), owner_tag: key(id), sealed: vec![], sealed_for: vec![],
        lifecycle: Joining::Active, joined_at: 1, names_count: 1, left_at: 0, to_box: None,
    });
}

// what the controller does first at every turn, a box's question or its own
// alarm (deployment.rs, `pin`)
fn settle(e: &mut Engine, now: u64) {
    if let Some(s) = e.sites_under.clone().filter(|s| s.check(e.box_domain.as_deref()).is_ok()) {
        e.doors.settle(&s, now);
    }
}

#[derive(Default)]
struct World {
    /// Cloudflare: each tunnel by id, and the boxes connected to it
    tunnels: BTreeMap<String, BTreeSet<String>>,
    name: Option<String>,
    made: u64,
    /// what each box has the key of, whatever it was told since
    keys: BTreeMap<String, BTreeSet<String>>,
    /// boxes that do not ask, and so do not change tunnels
    away: BTreeSet<String>,
}
impl World {
    fn step(&mut self, e: &mut Engine, now: u64) -> Option<Step> {
        settle(e, now);
        let doors = wanted(e, now);
        let mut step = e.doors.due(&doors, |k| trusted(e, k), now)?;
        let first = step.clone();
        loop {
            let did = match &step {
                Step::Make(_) => {
                    self.made += 1;
                    let id = format!("t{}", self.made);
                    self.tunnels.insert(id.clone(), BTreeSet::new());
                    Did::Made(id)
                }
                Step::Count(_, id) => Did::Counted(self.tunnels[id].len()),
                Step::Point(_, id) => {
                    self.name = Some(id.clone());
                    Did::Done
                }
                Step::Drop(_, id) => {
                    self.tunnels.remove(id);
                    Did::Done
                }
            };
            match e.doors.did(&step, did, doors.len(), now) {
                Some(next) => step = next,
                None => return Some(first),
            }
        }
    }
    /// every box asks, connects to what it is told and leaves the rest; one
    /// taken out keeps the keys it has and stays wherever they still work
    fn boxes(&mut self, e: &mut Engine, now: u64) {
        settle(e, now);
        let doors = wanted(e, now);
        for k in e.fleet.boxes.keys().cloned().collect::<Vec<_>>() {
            if self.away.contains(&k) {
                continue;
            }
            if trusted(e, &k) {
                let told: BTreeSet<String> = if doors.contains(&k) { e.doors.give(&k).into_iter().map(|t| t.1).collect() } else { BTreeSet::new() };
                self.keys.insert(k.clone(), told);
            }
            let has = self.keys.get(&k).cloned().unwrap_or_default();
            for (id, on) in &mut self.tunnels {
                if has.contains(id) { on.insert(k.clone()); } else { on.remove(&k); }
            }
        }
    }
    /// the boxes Cloudflare may send a visitor to now
    fn open(&self) -> BTreeSet<String> {
        self.name.as_ref().and_then(|n| self.tunnels.get(n)).cloned().unwrap_or_default()
    }
    /// half a minute at a time, the boxes asking after every step or before
    fn run(&mut self, e: &mut Engine, now: &mut u64, rounds: u64, boxes_first: bool, mut each: impl FnMut(&World, u64)) {
        for _ in 0..rounds {
            *now += 30;
            if boxes_first { self.boxes(e, *now); }
            self.step(e, *now);
            if !boxes_first { self.boxes(e, *now); }
            each(self, *now);
        }
    }
}

fn fleet(boxes: u64) -> (Engine, World, u64) {
    let now = 1_000_000;
    let mut e = Engine::new(1, now).unwrap();
    (1..=boxes).for_each(|i| a_box(&mut e, i, 100 + i, &[DOOR], now));
    (e, World::default(), now)
}

#[test]
fn a_box_taken_out_is_off_the_tunnel_within_minutes_and_no_visitor_waits() {
    for boxes_first in [true, false] {
        let (mut e, mut w, mut now) = fleet(4);
        w.run(&mut e, &mut now, 10, boxes_first, |_, _| {});
        assert_eq!(w.open(), (1..=4).map(key).collect());
        assert_eq!(w.tunnels.len(), 1);
        assert!(!e.doors.busy() && w.step(&mut e, now + 9_999).is_none(), "nothing to do while nothing changes");

        // box 2 lies: an admin takes it out, and it keeps the key it has
        e.fleet.boxes.get_mut(&key(2)).unwrap().lifecycle = Joining::Removed;
        let removed = now;
        let mut off = None;
        w.run(&mut e, &mut now, 20, boxes_first, |w, t| {
            assert!(w.open().iter().any(|k| *k != key(2)), "an honest door is open at every moment");
            if !w.open().contains(&key(2)) {
                off.get_or_insert(t);
            }
        });
        assert!(off.unwrap() - removed <= 150, "{:?}", off.unwrap() - removed);
        assert_eq!(w.open(), [1, 3, 4].map(key).into());
        assert_eq!(w.tunnels.len(), 1, "the tunnel it has the key of is deleted");
        assert!(!e.doors.tunnels.values().any(|t| t.given.contains(&key(2))));
        assert!(!e.doors.busy());
    }
}

#[test]
fn a_change_ends_though_boxes_come_and_go_or_do_not_answer() {
    // a box is taken out in every round while the change goes on
    let (mut e, mut w, mut now) = fleet(12);
    w.run(&mut e, &mut now, 10, true, |_, _| {});
    let first = w.name.clone();
    for i in 1..=8 {
        e.fleet.boxes.get_mut(&key(i)).unwrap().lifecycle = Joining::Retired;
        w.run(&mut e, &mut now, 1, true, |w, _| assert!(w.tunnels.len() <= 3));
    }
    w.run(&mut e, &mut now, 40, true, |w, _| assert!(w.open().iter().any(|k| *k > key(8))));
    assert_ne!(w.name, first);
    assert_eq!(w.open(), (9..=12).map(key).collect());

    // the others are all away: the one taken out is off after ten minutes
    // all the same
    let (mut e, mut w, mut now) = fleet(3);
    w.run(&mut e, &mut now, 10, true, |_, _| {});
    w.away = [1, 3].map(key).into();
    e.fleet.boxes.get_mut(&key(2)).unwrap().lifecycle = Joining::Removed;
    w.run(&mut e, &mut now, 30, true, |_, _| {});
    assert!(!w.open().contains(&key(2)));
    w.away.clear();
    w.run(&mut e, &mut now, 1, true, |_, _| {});
    assert_eq!(w.open(), [1, 3].map(key).into(), "back as soon as they answer");
}

#[test]
fn a_step_that_failed_or_no_longer_fits_changes_nothing() {
    let (mut e, _, now) = fleet(2);
    let doors = wanted(&e, now);
    let make = e.doors.due(&doors, |_| true, now).unwrap();
    assert_eq!(make, Step::Make(1));
    assert_eq!(e.doors.due(&doors, |_| true, now), Some(Step::Make(1)), "failed: due again");
    e.doors.did(&make, Did::Made("a".into()), 2, now);
    // the same step answered twice: the second tunnel is not taken up
    let before = e.doors.clone();
    e.doors.did(&make, Did::Made("b".into()), 2, now);
    e.doors.did(&Step::Point(1, "b".into()), Did::Done, 2, now);
    e.doors.did(&Step::Drop(7, "x".into()), Did::Done, 2, now);
    assert_eq!(e.doors, before);
    // the name goes over only once a box is on it
    assert_eq!(e.doors.did(&Step::Count(1, "a".into()), Did::Counted(0), 2, now + 30), None);
    assert_eq!(e.doors.did(&Step::Count(1, "a".into()), Did::Counted(1), 2, now + 60), Some(Step::Point(1, "a".into())));
    e.doors.did(&Step::Point(1, "a".into()), Did::Done, 2, now + 60);
    // the live one is never dropped
    e.doors.did(&Step::Drop(1, "a".into()), Did::Done, 2, now + 60);
    assert_eq!((e.doors.live, e.doors.tunnels.len()), (1, 1));
}

#[test]
fn doors_are_at_most_what_a_tunnel_takes_and_one_owner_does_not_fill_them() {
    let now = 1_000_000;
    let mut e = Engine::new(1, now).unwrap();
    // one member with forty boxes, then five with one each
    (1..=40).for_each(|i| a_box(&mut e, i, 500, &[DOOR], now));
    (41..=45).for_each(|i| a_box(&mut e, i, i, &[DOOR], now));
    a_box(&mut e, 50, 50, &[], now);
    a_box(&mut e, 51, 51, &[DOOR], now);
    e.state.nodes.get_mut(&51).unwrap().lifecycle = Lifecycle::Departing;
    let doors = wanted(&e, now);
    assert_eq!(doors.len(), DOORS);
    assert!((41..=45).all(|i| doors.contains(&key(i))));
    assert!(!doors.contains(&key(50)), "its release has no front door for sites");
    assert!(!doors.contains(&key(51)), "taken out");
    // those that are doors stay when more could be
    let mut w = World::default();
    let mut t = now;
    w.run(&mut e, &mut t, 10, true, |_, _| {});
    let before = wanted(&e, t);
    a_box(&mut e, 0xa, 500, &[DOOR], t);
    assert_eq!(wanted(&e, t), before);
    // after a restart the controller may think it heard of nobody for long:
    // nobody is sent away for that
    e.state.nodes.values_mut().for_each(|n| n.seen = 0);
    assert_eq!(wanted(&e, t), before);
    // one alone that is silent for a day gives its place to one that waits
    e.state.nodes.values_mut().for_each(|n| n.seen = t);
    let silent = before.iter().find(|k| e.fleet.boxes[*k].owner_key == key(500)).unwrap().clone();
    e.state.nodes.values_mut().find(|n| n.key == silent).unwrap().seen = t - 100_000;
    let after = wanted(&e, t);
    assert!(!after.contains(&silent) && after.len() == DOORS);
    // which is no reason to change the key: it is still in the fleet, as is
    // a paused one
    w.run(&mut e, &mut t, 10, true, |_, _| {});
    e.fleet.boxes.get_mut(&key(41)).unwrap().lifecycle = Joining::Paused;
    w.run(&mut e, &mut t, 10, true, |_, _| {});
    assert_eq!((w.made, w.open().contains(&key(41))), (1, false));
}

#[test]
fn sites_are_never_under_commontys_own_domain() {
    let at = |d: &str| Sites { domain: d.into(), zone: "z".into(), own: None, ..Default::default() }.check(Some("commonty.org"));
    assert!(at("sites.example").is_ok());
    for d in ["commonty.org", "sites.commonty.org", "org", "", "Sites.example", "sites..example", "sites.example/x", "*.example"] {
        assert!(at(d).is_err(), "{d}");
    }
    assert_eq!(Sites { domain: "sites.example".into(), zone: "z".into(), own: None, ..Default::default() }.name(), "*.sites.example");
}

#[test]
fn a_controller_without_sites_keeps_nothing_of_them() {
    let e = Engine::new(1, 1).unwrap();
    assert!(e.doors.is_empty());
    assert!(serde_json::to_value(&e).unwrap().get("doors").is_none());
    assert!(Doors::default().due(&BTreeSet::new(), |_| true, 9).is_none());
}

#[test]
fn under_commontys_own_domain_only_the_owners_boxes_have_the_key() {
    // as fleet.json says it
    let said = |more: serde_json::Value| {
        let mut v = serde_json::json!({ "domain": "commonty.org", "zone": "z" });
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value::<Sites>(v).unwrap()
    };
    assert!(said(serde_json::json!({ "ownerOnly": false, "doors": [], "own": null })).check(Some("commonty.org")).is_err());
    let only = said(serde_json::json!({ "ownerOnly": true, "doors": [key(2)] }));
    assert!(only.check(Some("commonty.org")).is_ok());
    // exactly that domain: nothing above it or below
    for d in ["org", "sites.commonty.org", "org.commonty"] {
        let s = Sites { domain: d.into(), ..only.clone() };
        assert_eq!(s.check(Some("commonty.org")).is_ok(), d == "org.commonty", "{d}");
    }

    let (mut e, mut w, mut now) = fleet(3);
    e.pinned.insert(key(1));
    w.run(&mut e, &mut now, 10, true, |_, _| {});
    assert_eq!(w.open().len(), 3);
    // switched to it: the third, some member's, is off the tunnel, and what it
    // kept works no more
    e.sites_under = Some(only);
    assert_eq!(wanted(&e, now), [key(1), key(2)].into());
    assert!(!trusted(&e, &key(3)));
    w.run(&mut e, &mut now, 10, true, |_, _| {});
    assert_eq!((w.open(), w.made), ([key(1), key(2)].into(), 2));
    assert!(w.tunnels.values().all(|on| !on.contains(&key(3))));
}

// `ownerOnly` lost from the file while the domain is still Commonty's
#[test]
fn a_domain_the_check_refuses_gives_nobody_a_key() {
    let (mut e, mut w, mut now) = fleet(3);
    e.pinned.insert(key(1));
    e.box_domain = Some("commonty.org".into());
    let mut s = Sites { domain: "commonty.org".into(), zone: "z".into(), owner_only: true, ..Default::default() };
    e.sites_under = Some(s.clone());
    w.run(&mut e, &mut now, 10, true, |_, _| {});
    assert_eq!(w.open(), [key(1)].into());
    s.owner_only = false;
    assert!(s.check(Some("commonty.org")).is_err());
    e.sites_under = Some(s);
    // as sites_door asks: whether there are sites, and wanted
    assert!(wanted(&e, now).is_empty(), "a box is given the key");
    assert!((1..=3).all(|i| !trusted(&e, &key(i))));
}

// from commonty.org for the owner alone to a domain of their own
#[test]
fn moving_to_a_domain_of_their_own_makes_its_name_and_a_key_only_the_new_doors_have() {
    let own = |domain: &str, owner_only| Sites { domain: domain.into(), zone: "z".into(), owner_only, ..Default::default() };
    let (mut e, mut w, mut now) = fleet(3);
    e.pinned.insert(key(1));
    e.sites_under = Some(own("commonty.org", true));
    w.run(&mut e, &mut now, 10, true, |_, _| {});
    let old = e.doors.live_id().to_string();
    assert_eq!(w.keys[&key(1)], [old.clone()].into());
    e.sites_under = Some(own("sites.example", false));
    w.name = None; // the wildcard under the new domain, which nothing made yet
    w.run(&mut e, &mut now, 100, true, |w, _| assert!(!w.keys.get(&key(3)).is_some_and(|k| k.contains(&old))));
    let given = w.keys.get(&key(3)).cloned().unwrap_or_default();
    assert!(w.name.is_some(), "no name under the new domain leads anywhere");
    assert!(!given.contains(&old), "a member's box has the key the names under commonty.org lead to");
    assert_eq!((w.open().len(), w.tunnels.len(), e.doors.busy()), (3, 1, false));
}

#[test]
fn the_old_names_go_before_the_old_tunnel_and_hold_up_no_key_for_long() {
    let mut e = fleet(2).0;
    let at = |domain: &str| Sites { domain: domain.into(), zone: "z".into(), owner_only: true, ..Default::default() };
    let doors: BTreeSet<String> = [key(1)].into();
    let d = &mut e.doors;
    d.settle(&at("commonty.org"), 0);
    d.did(&d.due(&doors, |_| true, 0).unwrap().clone(), Did::Made("t1".into()), 1, 0);
    assert_eq!(d.give(&key(1)).len(), 1);
    d.did(&Step::Point(1, "t1".into()), Did::Done, 1, 60);
    d.names.say(&serde_json::from_value(serde_json::json!({ "sites": { "blog--david": ["blog--david"] } })).unwrap(), "david").unwrap();
    let lead = d.names.due("t1", 60).unwrap();
    d.names.did(&lead, "t1", Ok(()), 60);

    // the same domain said again is no change, nor another box in the list
    d.settle(&Sites { boxes: doors.clone(), ..at("commonty.org") }, 90);
    assert!(d.before.is_none() && !d.busy());
    assert_eq!(d.staying(), Some("t1"));
    d.settle(&at("sites.example"), 100);
    // nor is a member's own domain led to a tunnel that is about to go
    assert_eq!(d.staying(), None);
    assert_eq!((d.give(&key(2)).len(), d.due(&doors, |_| true, 100), d.busy()), (0, None, true));
    let end = d.names.leaving(100).unwrap();
    // Cloudflare does not take it away: the key ends all the same, and the
    // record is asked for until it is gone
    d.names.did(&end, "t1", Err("no answer".into()), 100);
    assert_eq!((d.names.leaving(101), d.due(&doors, |_| true, 101)), (None, None));
    d.did(&d.due(&doors, |_| true, 800).unwrap().clone(), Did::Done, 1, 800);
    d.settle(&at("sites.example"), 810);
    assert!(d.tunnels.is_empty() && d.due(&doors, |_| true, 810).is_none() && d.ours().contains("t1"));
    d.names.did(&d.names.leaving(810).unwrap(), "t1", Ok(()), 810);
    d.settle(&at("sites.example"), 840);
    assert_eq!((d.due(&doors, |_| true, 840), d.live_id()), (Some(Step::Make(2)), ""));
    // the site keeps its place, and its name follows under the new domain
    assert_eq!(d.names.due("t2", 840), Some(commonty_control_worker::names::Step::Lead("blog--david".into())));
}
