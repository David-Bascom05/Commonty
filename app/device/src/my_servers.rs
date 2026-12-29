//! The servers a guest's device is on (docs/design/games.md, My servers). A
//! guest holds too few of the fleet's records to make their networks of
//! them, so a box is asked: the server's own by its game protocol while this
//! device is on its network, otherwise any box, by a signed frame through the
//! storage Worker. Its answer is checked here (`commonty_storage_net::
//! my_servers`), kept beside the device's other state so the list and the
//! networks are there at the next start, and made into this device's
//! networks. The fleet's relays come with it: a guest reads no reach book.
use crate::device::{now, Device};
use commonty_accounts_guests as rules;
use commonty_network::book::Records;
use commonty_storage_net::my_servers::{self, Mine};
use commonty_storage_net::remote::{fleet_routes, RemoteStore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

type Key = [u8; 32];

pub const FILE: &str = "guest-servers.json";
/// a placement lasts 36 hours, so a server that moved is found within these
const EVERY: u64 = 12 * 3600;
/// after an ask that said too little: this, twice as long each time
const AGAIN: u64 = 60;
const AGAIN_MOST: u64 = 2 * 3600;
/// a connection that ended, or a server's page no box answers, asks again no
/// sooner than this after the last answer
const LOST_EVERY: u64 = 15 * 60;
/// boxes asked by frame in one go: a device has 20 frames a day at each
const MOST_FRAMES: usize = 3;
/// answers that leave a server out before it is gone, unless its own box says so
const ENOUGH: usize = 2;
/// how long a box has to answer on the game protocol
pub const ASK_WAIT: Duration = Duration::from_secs(15);

/// What was heard, as kept on disk; checked again each time it is read
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Heard {
    account: String,
    /// when a box last answered
    at: u64,
    servers: Vec<Value>,
    relays: Vec<Value>,
    /// servers its boxes say this guest is off, each with the number of the
    /// record held then: a newer one naming them (a new invite) counts again
    off: BTreeMap<String, u64>,
}

/// What the signed records held say of this guest
#[derive(Default)]
struct Held {
    granted: Vec<String>,
    /// servers whose newer record no longer names them
    left: Vec<String>,
    numbers: BTreeMap<String, u64>,
}

fn thing(v: &Value) -> &str {
    v["thing"].as_str().unwrap_or_default()
}

impl Heard {
    /// The answers of some boxes (each with its key), taken in. A server
    /// left out is gone only by its own box's word, or by `enough` boxes':
    /// one that is behind takes nothing off the list
    fn take(&mut self, answers: &[(Key, Value)], held: &Held, enough: usize, check: &dyn Fn(&Value) -> Option<Mine>, now: u64) {
        if answers.is_empty() {
            return;
        }
        self.at = now;
        let mut named: BTreeMap<String, (u64, Value)> = BTreeMap::new();
        for v in answers.iter().flat_map(|(_, a)| a["servers"].as_array().into_iter().flatten()) {
            let Some(m) = check(v) else { continue };
            if named.get(&m.thing).is_none_or(|(seq, _)| m.seq > *seq) {
                named.insert(m.thing, (m.seq, v.clone()));
            }
        }
        let was: BTreeMap<String, Value> = std::mem::take(&mut self.servers).into_iter().map(|v| (thing(&v).to_string(), v)).collect();
        for t in held.granted.iter().chain(was.keys()).filter(|t| !named.contains_key(*t)).cloned().collect::<BTreeSet<_>>() {
            let before = was.get(&t);
            let own = before.and_then(check).map(|m| m.carrier);
            if answers.len() >= enough || own.is_some_and(|k| answers.iter().any(|(b, _)| *b == k)) {
                self.off.insert(t.clone(), held.numbers.get(&t).copied().unwrap_or(0));
            } else if let Some(v) = before {
                self.servers.push(v.clone());
            }
        }
        self.off.retain(|t, _| !named.contains_key(t));
        self.servers.extend(named.into_values().map(|(_, v)| v));
        self.servers.sort_by(|a, b| thing(a).cmp(thing(b)));
        let relays: Vec<Value> = answers.iter().flat_map(|(_, a)| a["relays"].as_array().cloned().unwrap_or_default()).collect();
        if !relays.is_empty() {
            self.relays = relays;
        }
    }

    /// The servers on the guest's list: those their records or a box say
    /// they are on, but none they left or were taken off
    fn listed(&self, held: &Held) -> Vec<String> {
        let all: BTreeSet<&str> = held.granted.iter().map(String::as_str).chain(self.servers.iter().map(thing)).collect();
        let off = |t: &str| self.off.get(t).is_some_and(|n| held.numbers.get(t).copied().unwrap_or(0) <= *n);
        all.into_iter().filter(|t| !off(t) && !held.left.iter().any(|l| l == t)).map(String::from).collect()
    }
}

/// When to ask, for this run
#[derive(Debug, Default)]
struct Turn {
    /// something happened that a box should hear or say
    wanted: bool,
    /// not before this
    after: u64,
    fails: u32,
    /// the servers' boxes this device was connected to when last looked
    up: BTreeSet<Key>,
    busy: bool,
}

impl Turn {
    fn due(&self, heard: &Heard, whole: bool, now: u64) -> bool {
        !self.busy && now >= self.after && (self.wanted || !whole || heard.at + EVERY <= now)
    }

    /// An ask begins: what is wanted from here on is for the next
    fn begins(&mut self) {
        self.busy = true;
        self.wanted = false;
    }

    /// An ask ended: `whole` when every listed server has its box
    fn ended(&mut self, whole: bool, now: u64) {
        self.busy = false;
        self.fails = if whole { 0 } else { self.fails + 1 };
        self.after = now + if whole { AGAIN } else { (AGAIN << self.fails.min(8)).min(AGAIN_MOST) };
    }

    /// The boxes connected now: one that went since the last look is asked
    /// about, for a guest taken off a server is told by that alone
    fn seen(&mut self, up: BTreeSet<Key>, heard: &Heard, now: u64) {
        if self.up.difference(&up).next().is_some() && heard.at + LOST_EVERY <= now {
            self.wanted = true;
        }
        self.up = up;
    }
}

#[derive(Default)]
pub struct MyServers {
    heard: std::sync::Mutex<Option<Heard>>,
    turn: std::sync::Mutex<Turn>,
}

fn locked<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// what one ask needs of the device, taken before anything is waited for
struct With {
    account: Key,
    chain: commonty_storage::account::Account,
    signer: Arc<dyn commonty_storage::keys::KeySigner>,
    // the signed list's boxes, as the catalog took them
    boxes: Vec<Key>,
    keeper: Arc<commonty_network::kept::Keeper>,
}

impl Device {
    fn guest_with(&self) -> Option<With> {
        if !self.bound().is_some_and(|b| b.guest) {
            return None;
        }
        let account = self.account_key().ok()?;
        let view = self.read_copy().ok()?;
        let boxes = view.cat.boxes.iter().filter_map(|b| commonty_storage_net::remote::parse_spec(&b.path).map(|(k, _)| k)).collect();
        Some(With { account, chain: view.account().clone(), signer: view.device_key(), boxes, keeper: self.privnet_keeper()? })
    }

    fn guest_check<'a>(&self, w: &'a With) -> impl Fn(&Value) -> Option<Mine> + 'a {
        let control = crate::privnet::control_key().and_then(|k| <Key>::try_from(hex::decode(k).ok()?).ok()).and_then(|k| ed25519_dalek::VerifyingKey::from_bytes(&k).ok());
        let me = w.signer.public();
        move |v| my_servers::mine(v, &me, control.as_ref()?, &w.boxes, now())
    }

    // as kept for this account, read from the disk once
    fn guest_heard(&self, account: &Key) -> Heard {
        let who = hex::encode(account);
        let mut h = locked(&self.my_servers.heard);
        if h.as_ref().is_none_or(|h| h.account != who) {
            let none = Heard { account: who, ..Heard::default() };
            match commonty_storage::kept::read(&self.dir.join(FILE)) {
                // another account's, or damaged: a box says it all again
                Ok(b) => *h = Some(b.and_then(|b| serde_json::from_slice::<Heard>(&b).ok()).filter(|h| h.account == none.account).unwrap_or(none)),
                // there but not read now: tried again at the next look
                Err(_) => return none,
            }
        }
        h.clone().unwrap_or_default()
    }

    fn guest_held(&self, w: &With) -> Held {
        let granted = rules::things_of(&w.keeper.guests(), &w.account);
        let records = w.keeper.server_records(&w.account);
        let left = records.iter().filter(|(t, _, on, _)| !on && !granted.contains(t)).map(|(t, ..)| t.clone()).collect();
        Held { granted, left, numbers: records.into_iter().map(|(t, n, ..)| (t, n)).collect() }
    }

    /// The guest's list: each server's thing, and its box and name on its
    /// network where a box has said them
    pub fn guest_list(&self) -> Vec<(String, Option<Mine>)> {
        let Some(w) = self.guest_with() else { return Vec::new() };
        let (heard, held, check) = (self.guest_heard(&w.account), self.guest_held(&w), self.guest_check(&w));
        let mut found: BTreeMap<String, Mine> = heard.servers.iter().filter_map(&check).map(|m| (m.thing.clone(), m)).collect();
        heard.listed(&held).into_iter().map(|t| { let m = found.remove(&t); (t, m) }).collect()
    }

    // the networks and relays as heard, put in place
    fn guest_place(&self, w: &With) {
        let heard = self.guest_heard(&w.account);
        let on: Vec<Mine> = self.guest_list().into_iter().filter_map(|(_, m)| m).collect();
        if let Some(worker) = &self.cfg.storage_key {
            let relays = my_servers::relays(&json!({ "relays": heard.relays }), worker, &w.boxes, now());
            self.net.guest_routes(relays, on.iter().map(|m| m.carrier));
        }
        w.keeper.set_given(Some(on.into_iter().map(|m| (m.until, m.network)).collect()));
    }

    /// After each sync and every few seconds: a guest's networks as last heard, and a box asked
    /// when that is due. A member's are made of the records
    pub fn guest_turn(&self) {
        let Some(w) = self.guest_with() else {
            // a guest locked keeps theirs
            if let (Some(k), false) = (self.privnet.held(), self.bound().is_some_and(|b| b.guest)) {
                k.set_given(None);
            }
            return;
        };
        self.guest_place(&w);
        let list = self.guest_list();
        if let Some((router, _, _)) = self.net.router() {
            let up = list.iter().filter_map(|(_, m)| m.as_ref()).map(|m| m.carrier).filter(|k| router.connected(&commonty_transport::NodeKey(*k))).collect();
            locked(&self.my_servers.turn).seen(up, &self.guest_heard(&w.account), now());
        }
        self.guest_ask_if_due(w, &list, false);
    }

    /// A box asked soon: an invite was taken or a server left (`now`: that a
    /// person just did this), or no box answers for a server
    pub fn guest_ask_again(&self, asked_now: bool) {
        let Some(w) = self.guest_with() else { return };
        {
            let mut t = locked(&self.my_servers.turn);
            if asked_now {
                (t.wanted, t.after, t.fails) = (true, 0, 0);
            } else if self.guest_heard(&w.account).at + LOST_EVERY <= now() {
                t.wanted = true;
            }
        }
        let list = self.guest_list();
        self.guest_place(&w);
        self.guest_ask_if_due(w, &list, asked_now);
    }

    fn guest_ask_if_due(&self, w: With, list: &[(String, Option<Mine>)], person: bool) {
        let whole = list.iter().all(|(_, m)| m.is_some());
        {
            let mut t = locked(&self.my_servers.turn);
            if !t.due(&self.guest_heard(&w.account), whole, now()) {
                return;
            }
            t.begins();
        }
        let d = self.clone();
        let list = list.to_vec();
        std::thread::spawn(move || {
            let whole = if person { d.guest_ask(&w, &list) } else { commonty_storage_net::relay_budget::background(|| d.guest_ask(&w, &list)) };
            locked(&d.my_servers.turn).ended(whole, now());
        });
    }

    // the boxes asked, and what they said put in place; whether every server
    // on the list has its box now
    fn guest_ask(&self, w: &With, list: &[(String, Option<Mine>)]) -> bool {
        let held = self.guest_held(w);
        // the newest records of its servers' guests: the one it was just
        // answered with, joining or leaving, is among them
        let records: Vec<Vec<u8>> = w.keeper.server_records(&w.account).into_iter().map(|(.., r)| r).take(4).collect();
        let asking = my_servers::asking(&w.chain, &records);
        let mut answers: Vec<(Key, Value)> = Vec::new();
        let named = |a: &[(Key, Value)]| list.iter().all(|(t, _)| a.iter().any(|(_, v)| v["servers"].as_array().is_some_and(|s| s.iter().any(|x| thing(x) == t))));
        let carriers: BTreeSet<Key> = list.iter().filter_map(|(_, m)| m.as_ref()).map(|m| m.carrier).collect();
        for k in carriers {
            if let Some(v) = self.game_box(&k, &json!({ "servers": asking })).and_then(|v| v.get("ok").cloned()) {
                answers.push((k, v));
            }
        }
        let enough = ENOUGH.min(w.boxes.len()).max(1);
        if let (Some(url), false) = (&self.cfg.storage_url, !answers.is_empty() && named(&answers)) {
            let mut others: Vec<Key> = w.boxes.iter().filter(|b| !answers.iter().any(|(k, _)| k == *b)).copied().collect();
            // whichever comes: guests spread over the boxes' counts
            let mut seed = [0u8; 32];
            let _ = getrandom::getrandom(&mut seed);
            others.sort_by_key(|k| std::array::from_fn::<u8, 32, _>(|i| k[i] ^ seed[i]));
            for k in others.into_iter().take(MOST_FRAMES) {
                let store = RemoteStore::new(k, w.signer.clone(), fleet_routes(&k, &[], url, &[]));
                match my_servers::ask(&store, &asking) {
                    Ok(v) => answers.push((k, v)),
                    Err(e) => eprintln!("a guest's servers, not from a box: {e}"),
                }
                if !answers.is_empty() && (named(&answers) || answers.len() >= enough) {
                    break;
                }
            }
        }
        let before = self.guest_list();
        {
            let check = self.guest_check(w);
            let mut heard = self.guest_heard(&w.account);
            heard.take(&answers, &held, enough, &check, now());
            if !answers.is_empty() {
                let kept = serde_json::to_vec(&heard).map_err(std::io::Error::other).and_then(|b| commonty_storage::kept::write(&self.dir.join(FILE), &b));
                if let Err(e) = kept {
                    eprintln!("a guest's servers, not kept: {e}");
                }
            }
            *locked(&self.my_servers.heard) = Some(heard);
        }
        self.guest_place(w);
        let after = self.guest_list();
        if after != before {
            locked(&self.changed).insert("games");
        }
        !answers.is_empty() && after.iter().all(|(_, m)| m.is_some())
    }

    /// One line to a box on its game protocol and its answer
    /// (commonty_storage_net::game); None when it is not reached
    pub fn game_box(&self, carrier: &Key, ask: &Value) -> Option<Value> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let view = self.read_copy().ok()?;
        let (addr, t, rt) = self.net.box_dial_key(&view, carrier)?;
        let ask = ask.to_string();
        let got = crate::net::off_runtime(|| {
            rt.block_on(async move {
                tokio::time::timeout(ASK_WAIT, async {
                    let conn = t.dial(&addr, commonty_storage_net::game::ALPN).await.ok()?;
                    let mut s = conn.open().await.ok()?;
                    s.send.write_all(ask.as_bytes()).await.ok()?;
                    s.send.shutdown().await.ok()?;
                    let mut out = Vec::new();
                    (&mut s.recv).take(1 << 20).read_to_end(&mut out).await.ok()?;
                    Some(out)
                })
                .await
                .ok()
                .flatten()
            })
        })?;
        serde_json::from_slice(&got).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_network::addr::NetId;
    use commonty_network::rules::{Kind, Network};

    // a server as an answer has it: its thing, its box and the count
    fn on(t: &str, carrier: u8, seq: u64) -> Value {
        json!({ "thing": t, "carrier": carrier, "seq": seq })
    }

    fn check(v: &Value) -> Option<Mine> {
        let t = v["thing"].as_str()?;
        Some(Mine {
            thing: t.into(),
            network: Network { id: NetId::of("game", t.as_bytes()), kind: Kind::Game, label: "sam".into(), nodes: vec![] },
            carrier: [v["carrier"].as_u64()? as u8; 32],
            until: 1,
            seq: v["seq"].as_u64()?,
        })
    }

    fn says(by: u8, servers: &[Value]) -> (Key, Value) {
        ([by; 32], json!({ "servers": servers, "relays": if servers.is_empty() { json!([]) } else { json!([{ "by": by }]) } }))
    }

    // the records held, each with the number 5
    fn held(granted: &[&str], left: &[&str]) -> Held {
        let own = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        Held { granted: own(granted), left: own(left), numbers: granted.iter().chain(left).map(|t| (t.to_string(), 5)).collect() }
    }

    fn list(h: &Heard, granted: &[&str], left: &[&str]) -> Vec<String> {
        h.listed(&held(granted, left))
    }

    #[test]
    fn one_box_that_is_behind_takes_nothing_off_a_guests_list() {
        let granted = held(&["craft", "cave"], &[]);
        let mut h = Heard::default();
        // before any box was asked: what the records say
        assert_eq!(list(&h, &["craft", "cave"], &[]), ["cave", "craft"]);
        h.take(&[says(1, &[on("craft", 7, 1), on("cave", 8, 1)])], &granted, 2, &check, 10);
        assert_eq!((h.servers.len(), h.at, h.relays.len()), (2, 10, 1));
        // no answer: nothing changes, not even when it was last heard
        let was = h.clone();
        h.take(&[], &granted, 2, &check, 20);
        assert_eq!(h, was);
        // one box says nothing: the list, the boxes and the relays stay
        h.take(&[says(1, &[])], &granted, 2, &check, 30);
        assert_eq!((list(&h, &["craft", "cave"], &[]).len(), h.servers.len(), h.relays.len()), (2, 2, 1));
        // the server's own box says so: gone, though the records held do not
        h.take(&[says(7, &[on("cave", 8, 1)])], &granted, 2, &check, 40);
        assert_eq!(list(&h, &["craft", "cave"], &[]), ["cave"]);
        // two boxes do
        h.take(&[says(1, &[]), says(2, &[])], &granted, 2, &check, 50);
        assert!(list(&h, &["craft", "cave"], &[]).is_empty() && h.servers.is_empty());
        // invited again, to one of them: its newer record brings back that one
        let mut again = held(&["craft", "cave"], &[]);
        again.numbers.insert("craft".into(), 6);
        assert_eq!(h.listed(&again), ["craft"]);
        // named again: back
        h.take(&[says(1, &[on("craft", 9, 2)])], &granted, 2, &check, 60);
        assert_eq!(list(&h, &["craft", "cave"], &[]), ["craft"]);
        // a fleet of one box: its word is enough
        h.take(&[says(1, &[])], &granted, 1, &check, 70);
        assert!(list(&h, &["craft"], &[]).is_empty());
    }

    #[test]
    fn the_newer_placement_counts_and_a_server_left_is_off_at_once() {
        let mut h = Heard::default();
        h.take(&[says(1, &[on("craft", 9, 5)]), says(2, &[on("craft", 7, 4), json!({ "thing": "forged" })])], &Held::default(), 2, &check, 1);
        assert_eq!(h.servers, [on("craft", 9, 5)]);
        // a server the records held lack (the answer to an accept was lost)
        assert_eq!(list(&h, &[], &[]), ["craft"]);
        assert!(list(&h, &[], &["craft"]).is_empty());
    }

    #[test]
    fn a_box_is_asked_when_there_is_a_reason_and_less_often_while_none_answers() {
        let (mut t, mut h) = (Turn::default(), Heard::default());
        assert!(t.due(&h, true, EVERY), "never asked");
        t.begins();
        assert!(!t.due(&h, false, EVERY), "one ask at a time");
        h.at = EVERY;
        // an invite taken meanwhile is asked about after it
        t.wanted = true;
        t.ended(true, EVERY);
        assert!(!t.due(&h, true, EVERY) && t.due(&h, true, EVERY + AGAIN));
        t.begins();
        t.ended(true, EVERY);
        assert!(!t.due(&h, true, EVERY + AGAIN) && t.due(&h, true, 2 * EVERY));
        // nobody answers: 60 frames a day at the very most, over all boxes
        let (mut now, mut asks) = (2 * EVERY, 0);
        while now < 2 * EVERY + 24 * 3600 {
            if t.due(&h, false, now) {
                t.begins();
                t.ended(false, now);
                asks += 1;
            }
            now += 15;
        }
        assert!((12..=20).contains(&asks), "{asks}");
        // a connection that ended is a reason, one still up or made is not
        let mut t = Turn::default();
        let later = h.at + LOST_EVERY;
        t.seen([[7; 32]].into(), &h, later);
        t.seen([[7; 32], [8; 32]].into(), &h, later);
        assert!(!t.wanted);
        t.seen([[8; 32]].into(), &h, later);
        assert!(t.wanted);
    }
}
