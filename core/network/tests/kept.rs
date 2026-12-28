// The private networks' records as they reach a node over the live change
// feed (docs/design/compute.md, Networking): a real users log, real account
// chains and a real access record from the users Worker's logic, the
// controller's placements and the names key's guests ledger. Every record is
// checked on arrival: a forged one or a stale one is refused and changes
// nothing; a removed member and a revoked device drop off at once; a device
// is sent only what makes up its own networks; and the records travel device
// to box, box to box and box to device over the feed itself.

use commonty_accounts::transport::Local;
use commonty_accounts::Users;
use commonty_accounts_core::access::Kind as AccessKind;
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_guests::{Grant, Guests};
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use commonty_feed::follow::Space;
use commonty_feed::{Event, Follower, FollowerConfig, Gate, Hub, ALPN as FEED};
use commonty_network::book::{self, Placement};
use commonty_network::kept::{self, Keeper, Ledger, Rec, Refused, Signers};
use commonty_network::netkey;
use commonty_network::records::Key;
use commonty_network::rules::Kind;
use commonty_storage::account::{Account, Member};
use commonty_storage::keys::{GenKeys, Keys};
use commonty_transport::mem::Hub as Switch;
use commonty_transport::{Kind as PeerKind, NodeAddr, NodeKey, Peer, Roster, Transport};
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

fn public(k: &SigningKey) -> Key {
    k.verifying_key().to_bytes()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

const CONTROLLER: u8 = 90;
const NAMES: u8 = 77;
const BOX1: u8 = 50;
const BOX2: u8 = 51;

struct Person {
    account: SigningKey,
    keys: Keys,
    devices: Vec<(&'static str, SigningKey)>,
    chain: Account,
}

impl Person {
    fn new(n: u8, devices: &[(&'static str, u8)]) -> Person {
        let keys = Keys::from_master([n; 32]);
        let devices: Vec<(&'static str, SigningKey)> = devices.iter().map(|(name, s)| (*name, key(*s))).collect();
        let mut chain = Account::new(keys.owner());
        chain
            .append(keys.signer(), 1, keys.recovery_public(), members(&devices), &GenKeys::from_secret([n; 32], &[2; 32]), None, &[])
            .unwrap();
        Person { account: key(n), keys, devices, chain }
    }

    fn id(&self) -> Key {
        public(&self.account)
    }

    fn device(&self) -> &SigningKey {
        &self.devices[0].1
    }

    // the chain again with these devices only: a revoke
    fn keep_only(&mut self, names: &[&str]) {
        self.devices.retain(|(n, _)| names.contains(n));
        let gen = self.chain.gen();
        self.chain
            .append(self.keys.signer(), gen + 1, self.keys.recovery_public(), members(&self.devices), &GenKeys::from_secret([3; 32], &[4; 32]), None, &[])
            .unwrap();
    }
}

fn members(d: &[(&'static str, SigningKey)]) -> Vec<Member> {
    d.iter().enumerate().map(|(i, (n, k))| Member { id: i as u64 + 1, name: n.to_string(), sign: public(k), seal: [5; 32] }).collect()
}

struct World {
    u: Users,
    local: Local,
    alice: Person,
    bob: Person,
    acme: Key,
    record: Key,
    signers: Signers,
}

impl World {
    fn new() -> World {
        let fleet = public(&key(200));
        let admins = vec![admin().public_key().to_openssh().unwrap()];
        let local = Local::new(Worker::new(fleet, admins.clone()));
        *local.now.lock().unwrap() = now();
        local.service.lock().unwrap().set_names_key(key(NAMES));
        let u = Users::new(Box::new(local.clone()), fleet, admins.clone());
        u.set_names_key(Some(public(&key(NAMES))));
        let alice = Person::new(1, &[("laptop", 21), ("tablet", 25)]);
        let bob = Person::new(2, &[("laptop", 22)]);
        let st = u.state().unwrap();
        let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: Action::Invite(alice.id()), at: 0 });
        let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
        u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
        let a = u.sign_up(&alice.account, "alice", alice.keys.signer(), alice.device(), None).unwrap();
        u.invite(&a, alice.device(), &bob.id(), None, None).unwrap();
        u.sign_up(&bob.account, "bob", bob.keys.signer(), bob.device(), None).unwrap();
        let acme = u.found(&a, alice.device(), "acme").unwrap();
        let record = u.access_create(&a, alice.device(), &acme, AccessKind::Work).unwrap();
        let (_, next) = u.access_state(&record, &a, alice.device()).unwrap();
        u.access_change(&record, next, &a, alice.device(), &json!({"do": "add", "key": hex::encode(bob.id()), "role": "member"})).unwrap();
        let signers = Signers { owner: fleet, admins, names: public(&key(NAMES)), controller: public(&key(CONTROLLER)) };
        World { u, local, alice, bob, acme, record, signers }
    }

    fn log(&self) -> Vec<Vec<u8>> {
        kept::log_records(&self.u.records(), self.u.signed_head())
    }

    fn access(&self) -> Vec<Vec<u8>> {
        let c = self.u.access_read(&self.record, &self.alice.id(), self.alice.device()).unwrap();
        kept::access_pages(&self.record, &c.changes)
    }

    fn placement(&self, owner: &Key, name: &str, on: u8, until: u64) -> Vec<u8> {
        place(&key(CONTROLLER), owner, name, on, until)
    }

    fn all(&self) -> Vec<Vec<u8>> {
        let mut r = self.log();
        r.push(kept::chain_record(&self.alice.chain));
        r.push(kept::chain_record(&self.bob.chain));
        r.extend(self.access());
        r.push(kept::sign_guests(&key(NAMES), &Ledger::of(1, &Guests::default())).encode());
        r.push(self.placement(&self.alice.id(), "db", BOX1, now() + 3600));
        r.push(self.placement(&self.acme, "ci", BOX2, now() + 3600));
        r
    }

    fn keeper(&self) -> Keeper {
        Keeper::new(self.signers.clone(), None)
    }
}

fn place(by: &SigningKey, owner: &Key, name: &str, on: u8, until: u64) -> Vec<u8> {
    place_seq(by, owner, name, on, until, until, false)
}

fn place_seq(by: &SigningKey, owner: &Key, name: &str, on: u8, until: u64, seq: u64, gone: bool) -> Vec<u8> {
    let p = Placement {
        owner: hex::encode(owner),
        name: name.into(),
        kind: "computer".into(),
        carrier: hex::encode(public(&key(on))),
        thing: String::new(),
        until,
        seq,
        gone,
    };
    Rec::Placement(book::sign(by, &p)).encode()
}

fn nk(k: &SigningKey) -> NodeKey {
    NodeKey(public(k))
}

fn on_any(k: &Keeper, n: &NodeKey) -> bool {
    k.networks(now()).iter().any(|x| x.carries(n))
}

#[test]
fn the_networks_come_from_the_records_as_checked() {
    let w = World::new();
    let k = w.keeper();
    let (kept, refused) = k.take(&w.all(), now());
    assert!(refused.is_empty(), "{refused:?}");
    assert_eq!(kept.len(), w.all().len());
    let nets = k.networks(now());
    let alice = nets.iter().find(|n| n.kind == Kind::Member && n.label == "alice").unwrap();
    assert!(alice.carries(&nk(&w.alice.devices[0].1)) && alice.carries(&nk(&w.alice.devices[1].1)));
    assert!(alice.carries(&nk(&key(BOX1))) && !alice.carries(&nk(w.bob.device())));
    let acme = nets.iter().find(|n| n.kind == Kind::Org).unwrap();
    assert_eq!(acme.label, "acme");
    assert!(acme.carries(&nk(w.alice.device())) && acme.carries(&nk(w.bob.device())) && acme.carries(&nk(&key(BOX2))));
}

#[test]
fn a_forged_record_is_refused_and_changes_nothing() {
    let w = World::new();
    let k = w.keeper();
    k.take(&w.all(), now());
    let before = (k.counts(), k.all());
    let forged: Vec<(&str, Vec<u8>)> = vec![
        ("a placement the controller did not sign", place(&key(91), &w.alice.id(), "evil", BOX2, now() + 7200)),
        ("a placement changed after signing", {
            let p = String::from_utf8(w.placement(&w.alice.id(), "db", BOX1, now() + 7200)).unwrap();
            p.replace(&hex::encode(public(&key(BOX1))), &hex::encode(public(&key(BOX2)))).into_bytes()
        }),
        ("a guests ledger the names key did not sign", kept::sign_guests(&key(78), &Ledger::of(9, &Guests::default())).encode()),
        ("a guests ledger changed after signing", {
            let g = Guests { grants: vec![Grant { guest: [7; 32], thing: "game:x".into(), by: w.alice.id(), at: 1 }], ..Guests::default() };
            let Rec::Guests { body, sig } = kept::sign_guests(&key(NAMES), &Ledger::of(9, &g)) else { unreachable!() };
            Rec::Guests { body: body.replace("game:x", "game:y"), sig }.encode()
        }),
        ("a chain at another root", {
            let thief = Keys::from_master([66; 32]);
            let mut a = Account::new(w.alice.keys.owner());
            a.append(thief.signer(), 1, thief.recovery_public(), members(&[("evil", key(66))]), &GenKeys::from_secret([6; 32], &[6; 32]), None, &[])
                .unwrap_or(());
            kept::chain_record(&a)
        }),
    ];
    for (what, r) in forged {
        let (kept, refused) = k.take(&[r], now());
        assert!(kept.is_empty(), "{what} was kept");
        assert!(matches!(refused[..], [Refused::Forged] | [Refused::Malformed]), "{what}: {refused:?}");
        assert_eq!((k.counts(), k.all()), before, "{what} changed what is held");
    }
    // the log and an access record, changed on the way, on a node new to them
    let fresh = w.keeper();
    let mut log = w.u.records();
    log[1].at += 1;
    let (_, refused) = fresh.take(&kept::log_pages(&log), now());
    assert_eq!(refused, vec![Refused::Forged]);
    assert_eq!(fresh.counts().0, 0);
    fresh.take(&w.log(), now());
    let mut c = w.u.access_read(&w.record, &w.alice.id(), w.alice.device()).unwrap().changes;
    c[1].change.op = c[1].change.op.replace("member", "admin");
    let (_, refused) = fresh.take(&kept::access_pages(&w.record, &c), now());
    assert_eq!(refused, vec![Refused::Forged]);
    assert_eq!(fresh.counts().2, 0);
    // a change without the users Worker's word on its place
    let mut c = w.u.access_read(&w.record, &w.alice.id(), w.alice.device()).unwrap().changes;
    c[0].attest.clear();
    assert_eq!(fresh.take(&kept::access_pages(&w.record, &c), now()).1, vec![Refused::Forged]);
    // a placement that ran out, or one longer than the controller gives
    assert_eq!(fresh.take(&[w.placement(&w.alice.id(), "db", BOX1, now() - 1)], now()).1, vec![Refused::Forged]);
    assert_eq!(fresh.take(&[w.placement(&w.alice.id(), "db", BOX1, now() + 3 * 86_400)], now()).1, vec![Refused::Forged]);
}

#[test]
fn a_stale_record_is_refused_and_changes_nothing() {
    let w = World::new();
    let k = w.keeper();
    k.take(&w.all(), now());
    let later = w.placement(&w.alice.id(), "db", BOX1, now() + 7200);
    assert!(k.take(&[later], now()).1.is_empty());
    let before = (k.counts(), k.all());
    let mut old_chain = Person::new(1, &[("laptop", 21), ("tablet", 25)]);
    let older = kept::chain_record(&old_chain.chain);
    old_chain.keep_only(&["laptop"]);
    let stale: Vec<(&str, Vec<u8>)> = vec![
        ("the placement before the newest", w.placement(&w.alice.id(), "db", BOX1, now() + 3600)),
        ("the same guests ledger version", kept::sign_guests(&key(NAMES), &Ledger::of(1, &Guests::default())).encode()),
        ("an older guests ledger", kept::sign_guests(&key(NAMES), &Ledger::of(0, &Guests::default())).encode()),
        ("a log page held already", w.log()[0].clone()),
        ("an access page held already", w.access()[0].clone()),
        ("the chain held", older),
    ];
    for (what, r) in stale {
        let (kept, refused) = k.take(&[r], now());
        assert!(kept.is_empty(), "{what} was kept");
        assert_eq!(refused, vec![Refused::Stale], "{what}");
        assert_eq!((k.counts(), k.all()), before, "{what} changed what is held");
    }
    // a newer chain, then the one it replaced: stale
    let newer = kept::chain_record(&old_chain.chain);
    assert!(k.take(&[newer], now()).1.is_empty());
    let first = kept::chain_record(&Person::new(1, &[("laptop", 21), ("tablet", 25)]).chain);
    assert_eq!(k.take(&[first], now()).1, vec![Refused::Stale]);
}

#[test]
fn a_removed_member_and_a_revoked_device_drop_off_at_once() {
    let mut w = World::new();
    let k = w.keeper();
    k.take(&w.all(), now());
    assert!(on_any(&k, &nk(w.bob.device())));
    assert!(on_any(&k, &nk(&w.alice.devices[1].1)));
    // alice's tablet revoked: her newer chain
    w.alice.keep_only(&["laptop"]);
    assert!(k.take(&[kept::chain_record(&w.alice.chain)], now()).1.is_empty());
    assert!(!on_any(&k, &nk(&key(25))), "the revoked tablet is on no network");
    assert!(on_any(&k, &nk(w.alice.device())));
    // bob removed: the log's next page
    let held = k.counts().0;
    let st = w.u.state().unwrap();
    let a = commonty_accounts_core::log::account_of(&st.names.accounts, &w.alice.id()).map(|i| st.names.accounts[i].key).unwrap();
    w.u.remove_member(&a, w.alice.device(), &w.bob.id()).unwrap();
    w.u.state().unwrap();
    let log = w.u.records();
    let tail = Rec::Log { from: held as u64, records: log[held..].to_vec() }.encode();
    let head = Rec::Head { head: w.u.signed_head().unwrap() }.encode();
    let (_, refused) = k.take(&[tail, head], now());
    assert!(refused.is_empty(), "{refused:?} held {held} log {}", log.len());
    assert!(!on_any(&k, &nk(w.bob.device())), "a removed member is on no network");
}

#[test]
fn a_device_is_sent_only_what_makes_its_own_networks() {
    let w = World::new();
    let k = w.keeper();
    k.take(&w.all(), now());
    let recs: Vec<Rec> = k.for_device(&public(w.bob.device()), now()).iter().map(|b| Rec::decode(b).unwrap()).collect();
    let placed: Vec<String> = recs
        .iter()
        .filter_map(|r| match r {
            Rec::Placement(s) => Some(serde_json::from_str::<Placement>(&s.placement).unwrap().name),
            _ => None,
        })
        .collect();
    assert_eq!(placed, vec!["ci".to_string()], "bob is on acme's network, not alice's own");
    assert!(recs.iter().any(|r| matches!(r, Rec::Access { .. })));
    // a device taking what it was sent builds the same network it is on
    let d = w.keeper();
    let (_, refused) = d.take(&k.for_device(&public(w.bob.device()), now()), now());
    assert!(refused.is_empty(), "{refused:?}");
    let mine = |k: &Keeper| {
        let mut v: Vec<String> = k.networks(now()).iter().filter(|n| n.carries(&nk(w.bob.device()))).map(|n| format!("{n:?}")).collect();
        v.sort();
        v
    };
    assert_eq!(mine(&d), mine(&k));
    // a key no chain lists gets nothing
    let stranger = k.for_device(&[9; 32], now());
    assert!(stranger.is_empty());
}

#[test]
fn a_placement_said_again_lasts_longer_and_a_tombstone_reaches_the_owners_devices() {
    let w = World::new();
    let k = w.keeper();
    k.take(&w.all(), now());
    let t = now();
    let first = place_seq(&key(CONTROLLER), &w.alice.id(), "web", 52, t + 3600, 5_000, false);
    assert!(k.take(std::slice::from_ref(&first), t).1.is_empty());
    // the same decision said again, lasting longer: taken
    let again = place_seq(&key(CONTROLLER), &w.alice.id(), "web", 52, t + 7200, 5_000, false);
    assert!(k.take(&[again], t).1.is_empty());
    // said again lasting no longer: stale
    assert_eq!(k.take(&[first], t).1, vec![Refused::Stale]);
    // removed: a tombstone with a higher count, and alice's devices hear it
    let gone = place_seq(&key(CONTROLLER), &w.alice.id(), "web", 52, t + 7200, 5_001, true);
    assert!(k.take(&[gone], t).1.is_empty());
    assert!(!k.networks(t).iter().any(|n| n.carries(&nk(&key(52)))));
    let told = |d: &SigningKey| {
        k.for_device(&public(d), t).iter().filter_map(|b| Rec::decode(b)).any(|r| match r {
            Rec::Placement(s) => serde_json::from_str::<Placement>(&s.placement).unwrap().gone,
            _ => false,
        })
    };
    assert!(told(w.alice.device()), "the owner's device hears of the tombstone");
    assert!(!told(w.bob.device()), "bob's does not: it was alice's own");
    // a device that held the placement drops it at once
    let d = w.keeper();
    d.take(&w.all(), t);
    d.take(&[place_seq(&key(CONTROLLER), &w.alice.id(), "web", 52, t + 3600, 5_000, false)], t);
    assert!(d.networks(t).iter().any(|n| n.carries(&nk(&key(52)))));
    d.take(&k.for_device(&public(w.alice.device()), t), t);
    assert!(!d.networks(t).iter().any(|n| n.carries(&nk(&key(52)))));
}

// The controller's own code signs them (core/control/worker, network.rs):
// the keeper takes what it says, a move and a removal included.
#[test]
fn the_controllers_placements_are_taken_as_it_signs_them() {
    use commonty_control_worker::network::{Answer, Places};
    let w = World::new();
    let k = w.keeper();
    k.take(&w.all(), now());
    let mut places = Places::default();
    let (alice, b1, b2) = (hex::encode(w.alice.id()), hex::encode(public(&key(61))), hex::encode(public(&key(62))));
    let told = |places: &Places, box_key: &str, carrier: u8| -> Vec<Vec<u8>> {
        let a: Answer = places.answer(box_key, &hex::encode(public(&key(carrier))), now(), &key(CONTROLLER)).unwrap();
        a.placements.into_iter().map(|s| Rec::Placement(book::Signed { placement: s.placement, signature: s.signature }).encode()).collect()
    };
    places.place(&alice, "web", "site", &b1, now()).unwrap();
    places.place(&alice, "craft", "game-server", &b1, now()).unwrap();
    let (_, refused) = k.take(&told(&places, &b1, 52), now());
    assert!(refused.is_empty(), "{refused:?}");
    let carriers = |k: &Keeper| k.networks(now()).iter().find(|n| n.label == "alice" && n.kind == Kind::Member).unwrap().nodes.iter().filter(|x| x.hosted).map(|x| (x.name.clone(), x.carrier)).collect::<Vec<_>>();
    assert!(carriers(&k).contains(&("web".into(), nk(&key(52)))));
    assert!(k.networks(now()).iter().any(|n| n.kind == Kind::Game), "a game server under its owner's thing");
    // said again half a day on: the same count, lasting longer, taken
    assert!(k.take(&told(&places, &b1, 52), now() + 1).1.iter().all(|r| *r == Refused::Stale));
    // moved to another box, then removed
    places.place(&alice, "web", "site", &b2, now()).unwrap();
    assert!(k.take(&told(&places, &b2, 53), now()).1.is_empty());
    assert!(carriers(&k).contains(&("web".into(), nk(&key(53)))) && !carriers(&k).contains(&("web".into(), nk(&key(52)))));
    places.remove(&alice, "web", now());
    assert!(k.take(&told(&places, &b2, 53), now()).1.is_empty());
    assert!(!carriers(&k).iter().any(|(n, _)| n == "web"));
    // the box it left says its old placement again: stale
    let mut old = Places { things: places.things.clone(), ..Default::default() };
    old.things.get_mut(&format!("{alice}/web")).unwrap().gone_until = 0;
    old.things.get_mut(&format!("{alice}/web")).unwrap().box_key = b2.clone();
    old.things.get_mut(&format!("{alice}/web")).unwrap().seq -= 2;
    let again = told(&old, &b2, 53);
    assert!(k.take(&again, now()).1.contains(&Refused::Stale));
    assert!(!carriers(&k).iter().any(|(n, _)| n == "web"));
}

// The users Worker's own logic orders guests' steps and signs the ledger
// (core/accounts/worker, guestbook.rs): an invite link to alice's server,
// gus taking it, alice revoking it. A node takes each ledger it signs, and
// gus is on the server's network exactly while his grant stands.
#[test]
fn the_users_workers_ledger_puts_a_guest_on_a_server_and_takes_him_off() {
    use commonty_accounts_worker::guestbook::Act as G;
    let w = World::new();
    let k = w.keeper();
    k.take(&w.all(), now());
    let gus = Person::new(3, &[("pc", 23)]);
    let st = w.u.state().unwrap();
    let a = commonty_accounts_core::log::account_of(&st.names.accounts, &w.alice.id()).map(|i| st.names.accounts[i].key).unwrap();
    let act = Act::Names(Entry { signer: a, seq: Users::next_names_seq(&st, &a), action: Action::InviteGuest(gus.id()), at: 0 });
    w.u.submit(vec![w.u.signed(&act, w.alice.device())], json!({})).unwrap();
    w.u.sign_up(&gus.account, "gus", gus.keys.signer(), gus.device(), None).unwrap();
    let craft = commonty_accounts_guests::game_thing(&w.alice.id(), "craft");
    let secret = [44u8; 32];
    let token = commonty_accounts_guests::link_key(&secret).verifying_key().to_bytes();
    w.u.guest_step(&w.alice.id(), w.alice.device(), &G::Invite { thing: craft.clone(), token: hex::encode(token) }).unwrap();
    // a server of bob's is not alice's to invite to
    let bobs = commonty_accounts_guests::game_thing(&w.bob.id(), "other");
    assert!(w.u.guest_step(&w.alice.id(), w.alice.device(), &G::Invite { thing: bobs, token: hex::encode([45u8; 32]) }).is_err());
    let proof = commonty_accounts_guests::prove(&secret, &gus.id());
    let ledger = w.u.guest_step(&gus.id(), gus.device(), &G::Accept { token: hex::encode(token), name: "Gus".into(), proof: hex::encode(proof) }).unwrap();
    let rec = ledger.to_string().into_bytes();
    // the newer log (gus's account) and his chain, then the ledger
    w.u.state().unwrap();
    let mut recs = kept::log_records(&w.u.records(), w.u.signed_head());
    recs.push(kept::chain_record(&gus.chain));
    recs.push(game_place(&w, &w.alice.id(), "craft", BOX2));
    recs.push(rec.clone());
    for r in &recs {
        let (_, refused) = k.take(std::slice::from_ref(r), now());
        assert!(refused.iter().all(|r| *r == Refused::Stale), "{refused:?} {}", String::from_utf8_lossy(&r[..80.min(r.len())]));
    }
    let game = |k: &Keeper| k.networks(now()).into_iter().find(|n| n.kind == Kind::Game).unwrap();
    assert!(game(&k).carries(&nk(gus.device())), "gus reaches alice's server");
    // what a box's relay asks of a guest's key: the ledger's grant to the
    // account whose chain lists it, for that thing only
    assert_eq!(k.guest_reaches(&nk(gus.device()).0, &craft), Some(true));
    assert_eq!(k.guest_reaches(&nk(gus.device()).0, &commonty_accounts_guests::game_thing(&w.alice.id(), "other")), Some(false));
    assert_eq!(k.guest_reaches(&nk(w.alice.device()).0, &craft), Some(false));
    // what the Worker serves a member's device is the same ledger, unchanged
    assert_eq!(w.u.guests_ledger(&w.alice.id(), w.alice.device()).unwrap(), ledger);
    // guests' names and grants go to no one else: not unsigned, not the old
    // GET, not a guest, not a key that is not the account's device
    use commonty_accounts::transport::Transport as _;
    for (method, path, body) in [
        ("GET", "/v1/guests", String::new()),
        ("POST", "/v1/guests/read", String::new()),
        ("POST", "/v1/guests/read", json!({ "account": hex::encode(w.alice.id()), "by": hex::encode(public(w.alice.device())), "time": now(), "signature": hex::encode([0u8; 64]) }).to_string()),
    ] {
        let a = w.local.call(method, path, body.as_bytes()).unwrap();
        let text = String::from_utf8_lossy(&a.body);
        assert!(a.status >= 400 && !text.contains("Gus"), "{method} {path}: {} {text}", a.status);
    }
    assert!(w.u.guests_ledger(&gus.id(), gus.device()).is_err(), "a guest reads no ledger");
    assert!(w.u.guests_ledger(&w.alice.id(), w.bob.device()).is_err(), "only the account's own device");
    assert_eq!(k.take(&[rec], now()).1, vec![Refused::Stale]);
    // revoked: the next version, and gus is off at once
    let after = w.u.guest_step(&w.alice.id(), w.alice.device(), &G::Revoke { guest: hex::encode(gus.id()), thing: craft.clone() }).unwrap();
    assert!(k.take(&[after.to_string().into_bytes()], now()).1.is_empty());
    assert!(!game(&k).carries(&nk(gus.device())));
    assert_eq!(k.guest_reaches(&nk(gus.device()).0, &craft), Some(false));
    assert_eq!(w.keeper().guest_reaches(&nk(gus.device()).0, &craft), None, "no ledger held, no answer");
}

// One owner who made servers under ever new names has used up their own
// room, a person's or an organisation's: another member's new server is
// placed and gets its list all the same. When the owner is removed their
// numbers go, and nothing they had signed counts again
#[test]
fn a_full_share_of_names_is_ones_own() {
    let w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("network-records.json");
    let k = Keeper::new(w.signers.clone(), Some(path.clone()));
    k.take(&w.all(), now());
    let numbers = |owner: &Key| {
        let kept = commonty_storage::kept::read_twice(&path.with_extension("marks"), |b| serde_json::from_slice::<(BTreeMap<String, u64>, BTreeMap<String, u64>)>(b).ok()).unwrap().unwrap();
        let of = hex::encode(owner);
        (kept.0.keys().filter(|n| n.starts_with(&of)).count(), kept.1.keys().filter(|n| n.contains(&of)).count())
    };
    // acme has one name already, "ci", and alice "db"
    for (owner, has) in [(w.bob.id(), 0), (w.acme, 1)] {
        let many: Vec<Vec<u8>> = (has..kept::MOST_NAMES_PER_OWNER).map(|i| game_place(&w, &owner, &format!("s{i}"), BOX1)).collect();
        let refused = k.take(&many, now()).1;
        assert!(refused.is_empty(), "{} of {} refused, first {:?}", refused.len(), many.len(), refused.first());
        assert_eq!(k.take(&[game_place(&w, &owner, "one-more", BOX1)], now()).1, vec![Refused::Stale]);
        // what is known goes on
        let mut later = Placement { owner: hex::encode(owner), name: "s7".into(), kind: "game-server".into(), carrier: hex::encode(public(&key(BOX2))), thing: commonty_accounts_guests::game_thing(&owner, "s7"), until: now() + 3600, seq: now() + 1, gone: false };
        assert!(k.take(&[Rec::Placement(book::sign(&key(CONTROLLER), &later)).encode()], now()).1.is_empty());
        later.seq -= 5;
        assert_eq!(k.take(&[Rec::Placement(book::sign(&key(CONTROLLER), &later)).encode()], now()).1, vec![Refused::Stale]);
    }
    let list = |owner: &Key, by: &SigningKey, v: u64| {
        let thing = commonty_accounts_guests::game_thing(owner, if *owner == w.bob.id() { "s7" } else { "new" });
        kept::sign_invites(by, &kept::Invites { thing, version: v, managers: vec![], invited: vec![] }).encode()
    };
    assert!(k.take(&[game_place(&w, &w.alice.id(), "new", BOX2)], now()).1.is_empty());
    assert!(k.take(&[list(&w.alice.id(), w.alice.device(), 1)], now()).1.is_empty());
    assert!(k.take(&[list(&w.bob.id(), w.bob.device(), 3)], now()).1.is_empty());
    assert_eq!((numbers(&w.bob.id()), numbers(&w.alice.id())), ((kept::MOST_NAMES_PER_OWNER, 1), (2, 1)));
    // bob is removed
    w.u.remove_member(&w.alice.id(), w.alice.device(), &w.bob.id()).unwrap();
    w.u.state().unwrap();
    k.take(&w.log(), now());
    k.take(&[game_place(&w, &w.alice.id(), "newer", BOX2)], now());
    assert_eq!((numbers(&w.bob.id()), numbers(&w.alice.id())), ((0, 0), (3, 1)), "bob's are gone, nobody else's");
    for v in [2, 3, 9] {
        assert!(!k.take(&[list(&w.bob.id(), w.bob.device(), v)], now()).1.is_empty(), "list {v} of a removed member");
    }
    assert!(!on_any(&k, &nk(w.bob.device())));
}

// One member signing list after list fills only their own servers' room:
// lists for servers never placed wait, past the cap an owner's are refused,
// and another member's list for a placed server is still taken. A list goes
// with its server's placement.
#[test]
fn one_members_flood_of_invite_lists_keeps_no_one_elses_out() {
    let w = World::new();
    let k = w.keeper();
    k.take(&w.all(), now());
    let list = |thing: String, v: u64| kept::Invites { thing, version: v, managers: vec![], invited: vec![] };
    // alice floods lists for servers that were never placed
    let flood: Vec<Vec<u8>> = (0..500)
        .map(|i| kept::sign_invites(w.alice.device(), &list(commonty_accounts_guests::game_thing(&w.alice.id(), &format!("s{i}")), 1)).encode())
        .collect();
    let (kept, refused) = k.take(&flood, now());
    assert!(kept.is_empty() && refused.iter().all(|r| *r == Refused::Early));
    // and for as many placed servers as her room holds, and one more
    let n = kept::MOST_LISTS_PER_OWNER + 1;
    let places: Vec<Vec<u8>> = (0..n).map(|i| game_place(&w, &w.alice.id(), &format!("p{i}"), BOX1)).collect();
    assert!(k.take(&places, now()).1.is_empty());
    let lists: Vec<Vec<u8>> = (0..n)
        .map(|i| kept::sign_invites(w.alice.device(), &list(commonty_accounts_guests::game_thing(&w.alice.id(), &format!("p{i}")), 1)).encode())
        .collect();
    let (kept, refused) = k.take(&lists, now());
    assert_eq!(kept.len(), kept::MOST_LISTS_PER_OWNER);
    assert_eq!(refused, vec![Refused::Stale]);
    // bob's server is still his to invite to
    let bobs = commonty_accounts_guests::game_thing(&w.bob.id(), "arena");
    assert!(k.take(&[game_place(&w, &w.bob.id(), "arena", BOX2)], now()).1.is_empty());
    assert!(k.take(&[kept::sign_invites(w.bob.device(), &list(bobs.clone(), 1)).encode()], now()).1.is_empty());
    assert_eq!(k.invite_lists(), kept::MOST_LISTS_PER_OWNER + 1);
    // bob's server taken off: its list goes with it
    let t = now();
    let gone = Placement {
        owner: hex::encode(w.bob.id()),
        name: "arena".into(),
        kind: "game-server".into(),
        carrier: hex::encode(public(&key(BOX2))),
        thing: bobs,
        until: t + 3600,
        seq: t + 1,
        gone: true,
    };
    assert!(k.take(&[Rec::Placement(book::sign(&key(CONTROLLER), &gone)).encode()], t).1.is_empty());
    assert_eq!(k.invite_lists(), kept::MOST_LISTS_PER_OWNER);
}

// A list goes with its server, its version does not: placed again, an old
// list (a guest since taken off) said again is stale, here and after a restart.
#[test]
fn an_old_invite_list_is_stale_when_its_server_is_placed_again() {
    let w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("network-records.json");
    let k = Keeper::new(w.signers.clone(), Some(path.clone()));
    k.take(&w.all(), now());
    let craft = commonty_accounts_guests::game_thing(&w.alice.id(), "craft");
    let list = |v: u64, invited: Vec<Key>| kept::Invites { thing: craft.clone(), version: v, managers: vec![], invited: invited.iter().map(hex::encode).collect() };
    let place = |seq: u64, gone: bool| {
        let t = now();
        let p = Placement {
            owner: hex::encode(w.alice.id()),
            name: "craft".into(),
            kind: "game-server".into(),
            carrier: hex::encode(public(&key(BOX2))),
            thing: craft.clone(),
            until: t + 3600,
            seq,
            gone,
        };
        Rec::Placement(book::sign(&key(CONTROLLER), &p)).encode()
    };
    let old = kept::sign_invites(w.alice.device(), &list(1, vec![w.bob.id()])).encode();
    assert!(k.take(&[place(10, false), old.clone()], now()).1.is_empty());
    assert!(k.take(&[kept::sign_invites(w.alice.device(), &list(2, vec![])).encode()], now()).1.is_empty());
    // taken off, then placed again
    assert!(k.take(&[place(11, true)], now()).1.is_empty());
    assert_eq!(k.invite_lists(), 0);
    assert!(k.take(&[place(12, false)], now()).1.is_empty());
    assert_eq!(k.take(std::slice::from_ref(&old), now()).1, vec![Refused::Stale]);
    let game = |k: &Keeper| k.networks(now()).into_iter().find(|n| n.kind == Kind::Game).unwrap();
    assert!(!game(&k).carries(&nk(w.bob.device())));
    // the same after a restart
    let again = Keeper::new(w.signers.clone(), Some(path));
    assert_eq!(again.take(&[old], now()).1, vec![Refused::Stale]);
}

// The kept records damaged at any place, or the marks: what was held is held,
// and an older record is still known for one. Only with the newest file
// damaged is the last change missing: what it replaced is refused, and it is
// taken when it is sent again, as all is on every new link between boxes. A file that cannot be read now is left as it is
#[test]
fn damage_to_what_is_kept_forgets_nothing() {
    use commonty_storage::kept as files;
    let w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("network-records.json");
    let craft = commonty_accounts_guests::game_thing(&w.alice.id(), "craft");
    let list = |v: u64| kept::sign_invites(w.alice.device(), &kept::Invites { thing: craft.clone(), version: v, managers: vec![], invited: vec![] }).encode();
    {
        let k = Keeper::new(w.signers.clone(), Some(path.clone()));
        k.take(&w.all(), now());
        k.take(&[game_place(&w, &w.alice.id(), "craft", BOX2), list(1)], now());
        k.take(&[list(2)], now());
        k.take(&[list(3)], now());
    }
    let marks = files::twins(&path.with_extension("marks"));
    let last = dir.path().join("network-records.json.last");
    let names = [&path, &last, &marks[0], &marks[1]];
    let whole: Vec<Vec<u8>> = names.iter().map(|n| std::fs::read(n).unwrap()).collect();
    let open = || Keeper::new(w.signers.clone(), Some(path.clone()));
    let held = open().all().len();
    for (n, name) in names.iter().enumerate() {
        let step = (whole[n].len() / 12).max(1);
        for bad in files::every_damage(&whole[n]).step_by(step) {
            for (n, w) in names.iter().zip(&whole) {
                std::fs::write(n, w).unwrap();
            }
            std::fs::write(name, bad).unwrap();
            let k = open();
            let there = k.all().len();
            assert!(there == held || (n == 0 && there == held - 1), "damage to {}: {there} of {held}", name.display());
            assert_eq!(k.take(&[list(2)], now()).1, vec![Refused::Stale], "damage to {}", name.display());
            assert_eq!(k.take(&[list(3)], now()).1.is_empty(), there < held);
            assert!(k.all().len() == held && k.all().contains(&list(3)));
        }
    }
    // not to be read now: nothing is written there, and it is read once it can be
    std::fs::rename(&path, dir.path().join("away")).unwrap();
    std::fs::create_dir(&path).unwrap();
    let k = open();
    k.take(&w.all(), now());
    assert!(path.is_dir());
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(dir.path().join("away"), &path).unwrap();
    k.take(&[game_place(&w, &w.bob.id(), "other", BOX2)], now());
    assert!(k.all().len() > held);
    assert_eq!(open().take(&[list(2)], now()).1, vec![Refused::Stale]);
}

// A node that starts before its disk can be read takes what comes; when the
// disk is read after all, nothing older than either comes to stand
#[test]
fn records_read_late_are_judged_by_every_number_seen() {
    let w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("network-records.json");
    let t = now();
    let place = |seq: u64, on: u8| {
        let p = Placement {
            owner: hex::encode(w.alice.id()),
            name: "craft".into(),
            kind: "game-server".into(),
            carrier: hex::encode(public(&key(on))),
            thing: commonty_accounts_guests::game_thing(&w.alice.id(), "craft"),
            until: t + 3600,
            seq,
            gone: false,
        };
        Rec::Placement(book::sign(&key(CONTROLLER), &p)).encode()
    };
    let before = {
        let k = Keeper::new(w.signers.clone(), Some(path.clone()));
        k.take(&w.all(), t);
        k.take(&[place(10, BOX1)], t);
        k.all().len()
    };
    for (seq, stands) in [(9, 10), (11, 11)] {
        let hide = |on: bool| {
            for f in ["network-records.json", "network-records.json.last", "network-records.marks.twin", "network-records.marks.kept"] {
                let (at, away) = (dir.path().join(f), dir.path().join(format!("away-{f}")));
                if on {
                    std::fs::rename(&at, &away).unwrap();
                    std::fs::create_dir(&at).unwrap();
                } else {
                    std::fs::remove_dir(&at).unwrap();
                    std::fs::rename(&away, &at).unwrap();
                }
            }
        };
        hide(true);
        let k = Keeper::new(w.signers.clone(), Some(path.clone()));
        assert!(k.take(&[place(seq, BOX2)], t).1.is_empty(), "nothing newer is known yet");
        hide(false);
        // the next change reads the disk first
        k.take(&w.all(), t);
        assert_eq!(k.all().len(), before);
        for older in 1..stands {
            assert_eq!(k.take(&[place(older, BOX2)], t).1, vec![Refused::Stale], "{older} after {stands}");
        }
        assert!(k.all().contains(&place(stands, if stands == 10 { BOX1 } else { BOX2 })), "{stands} stands");
    }
}

fn game_place(w: &World, owner: &Key, name: &str, on: u8) -> Vec<u8> {
    let t = now();
    let p = Placement {
        owner: hex::encode(owner),
        name: name.into(),
        kind: "game-server".into(),
        carrier: hex::encode(public(&key(on))),
        thing: commonty_accounts_guests::game_thing(owner, name),
        until: t + 3600,
        seq: t,
        gone: false,
    };
    let _ = w;
    Rec::Placement(book::sign(&key(CONTROLLER), &p)).encode()
}

#[test]
fn an_invite_list_is_its_owners_word() {
    let w = World::new();
    let k = w.keeper();
    k.take(&w.all(), now());
    let craft = commonty_accounts_guests::game_thing(&w.alice.id(), "craft");
    assert!(k.take(&[game_place(&w, &w.alice.id(), "craft", BOX2)], now()).1.is_empty());
    // a server's thing must name its owner: one placed under another name is nothing
    let mut p: Placement = match Rec::decode(&game_place(&w, &w.alice.id(), "mine", BOX2)) {
        Some(Rec::Placement(s)) => serde_json::from_str(&s.placement).unwrap(),
        _ => unreachable!(),
    };
    p.thing = commonty_accounts_guests::game_thing(&w.bob.id(), "mine");
    assert!(k.take(&[Rec::Placement(book::sign(&key(CONTROLLER), &p)).encode()], now()).1.is_empty());
    assert_eq!(k.networks(now()).iter().filter(|n| n.kind == Kind::Game).count(), 1, "a server under another's name is nothing");
    let game = |k: &Keeper| k.networks(now()).into_iter().find(|n| n.kind == Kind::Game).unwrap();
    assert!(!game(&k).carries(&nk(w.bob.device())));
    let list = |v: u64, invited: Vec<Key>| kept::Invites {
        thing: craft.clone(),
        version: v,
        managers: vec![],
        invited: invited.iter().map(hex::encode).collect(),
    };
    // bob's device cannot invite himself to alice's server
    let by_bob = kept::sign_invites(w.bob.device(), &list(1, vec![w.bob.id()])).encode();
    assert_eq!(k.take(&[by_bob], now()).1, vec![Refused::Forged]);
    // nor can a list alice signed be changed on the way
    let Rec::Invites { body, by, sig } = kept::sign_invites(w.alice.device(), &list(1, vec![])) else { unreachable!() };
    let changed = Rec::Invites { body: body.replace("\"invited\":[]", &format!("\"invited\":[\"{}\"]", hex::encode(w.bob.id()))), by, sig };
    assert_eq!(k.take(&[changed.encode()], now()).1, vec![Refused::Forged]);
    // alice's own device: taken, and bob joins her server
    assert!(k.take(&[kept::sign_invites(w.alice.device(), &list(2, vec![w.bob.id()])).encode()], now()).1.is_empty());
    assert!(game(&k).carries(&nk(w.bob.device())));
    assert_eq!(k.take(&[kept::sign_invites(w.alice.device(), &list(2, vec![])).encode()], now()).1, vec![Refused::Stale]);
    // bob's device is sent the list of the server it is on
    assert!(k.for_device(&public(w.bob.device()), now()).iter().any(|b| matches!(Rec::decode(b), Some(Rec::Invites { .. }))));
    // taken off: the next version
    assert!(k.take(&[kept::sign_invites(w.alice.device(), &list(3, vec![])).encode()], now()).1.is_empty());
    assert!(!game(&k).carries(&nk(w.bob.device())));
    // acme's server: alice owns acme (Manage), bob is only a member there
    let acme_craft = commonty_accounts_guests::game_thing(&w.acme, "arena");
    let acme_list = |v: u64| kept::Invites { thing: acme_craft.clone(), version: v, managers: vec![], invited: vec![] };
    // not placed yet: the list waits for its server, and bob's is forged
    assert_eq!(k.take(&[kept::sign_invites(w.alice.device(), &acme_list(1)).encode()], now()).1, vec![Refused::Early]);
    assert_eq!(k.take(&[kept::sign_invites(w.bob.device(), &acme_list(2)).encode()], now()).1, vec![Refused::Forged]);
    // placed: the list held is taken with the placement
    let (kept, refused) = k.take(&[game_place(&w, &w.acme, "arena", BOX1)], now());
    assert!(refused.is_empty(), "{refused:?}");
    assert_eq!(kept.len(), 2, "the placement and the list that waited for it");
    assert_eq!(k.invite_lists(), 2);
    // and bob, only a member of acme, still cannot sign its list
    assert_eq!(k.take(&[kept::sign_invites(w.bob.device(), &acme_list(3)).encode()], now()).1, vec![Refused::Forged]);
    assert_eq!(k.take(&[kept::sign_invites(w.alice.device(), &acme_list(1)).encode()], now()).1, vec![Refused::Stale]);
}

#[test]
fn what_is_kept_is_read_back_and_checked_again() {
    let w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("network-records.json");
    let k = Keeper::new(w.signers.clone(), Some(path.clone()));
    k.take(&w.all(), now());
    let again = Keeper::new(w.signers.clone(), Some(path.clone()));
    assert_eq!(again.counts(), k.counts());
    // a file changed on disk keeps nothing it does not check
    let s = std::fs::read_to_string(&path).unwrap().replace(&hex::encode(public(&key(BOX1))), &hex::encode(public(&key(BOX2))));
    std::fs::write(&path, s).unwrap();
    let changed = Keeper::new(w.signers.clone(), Some(path));
    assert_eq!(changed.counts().4, 1, "the altered placement is not kept");
}

// --- over the feed itself ---

struct Anyone;
impl Gate for Anyone {
    fn may_read(&self, _: &Key, _: &str, _: Option<&Key>) -> bool {
        true
    }
    fn serves(&self, _: &str) -> bool {
        true
    }
}

struct Node {
    hub: Arc<Hub>,
    keeper: Arc<Keeper>,
}

fn boxed(switch: &Arc<Switch>, roster: &Arc<Roster>, b: u8, others: Vec<u8>, signers: &Signers) -> Node {
    roster.set(nk(&key(b)), Peer { kind: PeerKind::Box, name: format!("box{b}"), owner: String::new() });
    let t: Arc<dyn Transport> = switch.node(nk(&key(b)), roster.clone(), vec![FEED.to_vec()]);
    let hub = Hub::new(nk(&key(b)), Arc::new(Anyone), None, None);
    let keeper = Arc::new(Keeper::new(signers.clone(), None));
    hub.set_carry(keeper.clone());
    let (h, t2) = (hub.clone(), t.clone());
    tokio::spawn(async move {
        while let Some(c) = t2.accept().await {
            tokio::spawn(h.clone().handle(c));
        }
    });
    let all: Vec<NodeAddr> = others.iter().map(|o| NodeAddr::new(nk(&key(*o)))).collect();
    tokio::spawn(hub.clone().keep_links(t, Arc::new(move || all.clone())));
    Node { hub, keeper }
}

fn device(switch: &Arc<Switch>, roster: &Arc<Roster>, d: &SigningKey, to: u8, signers: &Signers) -> (Follower, Arc<Keeper>) {
    roster.set(nk(d), Peer { kind: PeerKind::Device, name: "laptop".into(), owner: String::new() });
    let t: Arc<dyn Transport> = switch.node(nk(d), roster.clone(), vec![]);
    let keeper = Arc::new(Keeper::new(signers.clone(), None));
    let dk = d.clone();
    let cfg = FollowerConfig {
        me: public(d),
        seal: [0; 32],
        push: vec![],
        sign: Arc::new(move |m| Signer::sign(&dk, m).to_bytes()),
        readers: Arc::new(|_, _| None),
    };
    let k2 = keeper.clone();
    let f = Follower::start(
        &tokio::runtime::Handle::current(),
        t,
        vec![NodeAddr::new(nk(&key(to)))],
        vec![Space { prefix: format!("o/{}/", hex::encode([1u8; 32])), reader: None }],
        cfg,
        Arc::new(move |e| {
            if let Event::Records(r) = e {
                k2.take(&r, now());
            }
        }),
    );
    (f, keeper)
}

async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..500 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn records_travel_device_to_box_to_box_to_device_and_forgeries_stop_at_the_first() {
    let w = tokio::task::spawn_blocking(World::new).await.unwrap();
    let (switch, roster) = (Switch::new(), Roster::new());
    let b1 = boxed(&switch, &roster, BOX1, vec![BOX2], &w.signers);
    let b2 = boxed(&switch, &roster, BOX2, vec![BOX1], &w.signers);
    // box1 holds the log, the chains and the placements (its own sources)
    let mut own = w.log();
    own.push(kept::chain_record(&w.alice.chain));
    own.push(kept::chain_record(&w.bob.chain));
    own.push(w.placement(&w.acme, "ci", BOX2, now() + 3600));
    let (h1, o1) = (b1.hub.clone(), own.clone());
    assert_eq!(tokio::task::spawn_blocking(move || h1.offer(o1)).await.unwrap(), own.len());
    // alice's laptop follows box1 and offers acme's access record, as it read it
    let (fa, ka) = device(&switch, &roster, w.alice.device(), BOX1, &w.signers);
    fa.offer(w.access());
    until("box1 keeps acme's record", || b1.keeper.counts().2 == 1).await;
    until("box2 has everything box1 has", || b2.keeper.counts() == b1.keeper.counts()).await;
    // bob's laptop follows box2 and builds acme's network from what it is sent
    let (_fb, kb) = device(&switch, &roster, w.bob.device(), BOX2, &w.signers);
    until("bob's laptop is on acme's network", || {
        kb.networks(now()).iter().any(|n| n.kind == Kind::Org && n.carries(&nk(w.alice.device())) && n.carries(&nk(&key(BOX2))))
    })
    .await;
    until("alice's laptop too", || ka.networks(now()).iter().any(|n| n.kind == Kind::Org && n.carries(&nk(w.bob.device())))).await;
    // a forged placement offered by a device: kept nowhere
    fa.offer(vec![place(&key(91), &w.alice.id(), "evil", BOX2, now() + 3600)]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    for k in [&b1.keeper, &b2.keeper, &kb] {
        assert!(!k.all().iter().any(|r| String::from_utf8_lossy(r).contains("evil")));
    }
    // a newer placement at box2 (its control agent's) reaches alice's laptop on box1
    let (h2, p) = (b2.hub.clone(), w.placement(&w.acme, "ci2", BOX2, now() + 3600));
    tokio::task::spawn_blocking(move || h2.offer(vec![p])).await.unwrap();
    until("the new placement reaches alice", || ka.networks(now()).iter().any(|n| n.nodes.iter().any(|x| x.name == "ci2"))).await;
}

// S + L, the same signature in a form a strict check refuses
fn non_canonical(sig_hex: &str) -> String {
    const L: [u8; 32] = [
        0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
    ];
    let mut b = hex::decode(sig_hex).unwrap();
    let mut carry = 0u16;
    for i in 0..32 {
        let v = b[32 + i] as u16 + L[i] as u16 + carry;
        b[32 + i] = v as u8;
        carry = v >> 8;
    }
    hex::encode(b)
}

#[test]
fn weak_signer_keys_and_non_canonical_signatures_are_refused() {
    let w = World::new();
    // the identity point (all-zero y = 1 encoding) and the zero key: small order
    let mut ident = [0u8; 32];
    ident[0] = 1;
    for weak in [[0u8; 32], ident] {
        let signers = Signers { controller: weak, names: weak, ..w.signers.clone() };
        let k = Keeper::new(signers, None);
        k.take(&w.log(), now());
        let (kept, refused) = k.take(&[w.placement(&w.alice.id(), "db", BOX1, now() + 3600)], now());
        assert!(kept.is_empty() && refused == vec![Refused::Forged], "a placement under a weak controller key: {refused:?}");
        let g = kept::sign_guests(&key(NAMES), &Ledger::of(1, &Guests::default())).encode();
        assert_eq!(k.take(&[g], now()).1, vec![Refused::Forged], "a ledger under a weak names key");
        assert_eq!(k.take(&w.access(), now()).1.first(), Some(&Refused::Forged), "an access record under a weak names key");
    }
    let k = w.keeper();
    k.take(&w.log(), now());
    let Rec::Placement(mut s) = Rec::decode(&w.placement(&w.alice.id(), "db", BOX1, now() + 3600)).unwrap() else { unreachable!() };
    s.signature = non_canonical(&s.signature);
    assert_eq!(k.take(&[Rec::Placement(s).encode()], now()).1, vec![Refused::Forged]);
    let Rec::Guests { body, sig } = kept::sign_guests(&key(NAMES), &Ledger::of(1, &Guests::default())) else { unreachable!() };
    assert_eq!(k.take(&[Rec::Guests { body, sig: non_canonical(&sig) }.encode()], now()).1, vec![Refused::Forged]);
    assert_eq!(k.counts().4, 0);
}

#[test]
fn the_controllers_count_orders_placements_and_a_tombstone_ends_one() {
    let w = World::new();
    let k = w.keeper();
    k.take(&w.all(), now());
    let c = key(CONTROLLER);
    let db = |k: &Keeper| k.networks(now()).iter().flat_map(|n| n.nodes.clone()).filter(|x| x.name == "db").map(|x| x.carrier).collect::<Vec<_>>();
    assert_eq!(db(&k), vec![nk(&key(BOX1))]);
    // moved to box2, said with a shorter life but a higher count: it wins
    let moved = place_seq(&c, &w.alice.id(), "db", BOX2, now() + 60, now() + 7200, false);
    assert!(k.take(&[moved], now()).1.is_empty());
    assert_eq!(db(&k), vec![nk(&key(BOX2))]);
    // the old long-lived one again: stale
    assert_eq!(k.take(&[place_seq(&c, &w.alice.id(), "db", BOX1, now() + 86_400, now() + 3600, false)], now()).1, vec![Refused::Stale]);
    assert_eq!(db(&k), vec![nk(&key(BOX2))]);
    // a tombstone ends it, and nothing older brings it back
    assert!(k.take(&[place_seq(&c, &w.alice.id(), "db", BOX2, now() + 86_400, now() + 7201, true)], now()).1.is_empty());
    assert!(db(&k).is_empty());
    assert_eq!(k.take(&[place_seq(&c, &w.alice.id(), "db", BOX2, now() + 86_400, now() + 7200, false)], now()).1, vec![Refused::Stale]);
    assert!(db(&k).is_empty());
    // a tombstone the controller did not sign ends nothing
    let k2 = w.keeper();
    k2.take(&w.all(), now());
    assert_eq!(k2.take(&[place_seq(&key(91), &w.alice.id(), "db", BOX1, now() + 86_400, u64::MAX, true)], now()).1, vec![Refused::Forged]);
    assert_eq!(db(&k2), vec![nk(&key(BOX1))]);
}

#[test]
fn a_removed_members_device_is_sent_nothing() {
    let w = World::new();
    let k = w.keeper();
    k.take(&w.all(), now());
    let bob = public(w.bob.device());
    assert!(!k.for_device(&bob, now()).is_empty());
    let held = k.counts().0;
    let st = w.u.state().unwrap();
    let a = commonty_accounts_core::log::account_of(&st.names.accounts, &w.alice.id()).map(|i| st.names.accounts[i].key).unwrap();
    w.u.remove_member(&a, w.alice.device(), &w.bob.id()).unwrap();
    w.u.state().unwrap();
    let log = w.u.records();
    let head = Rec::Head { head: w.u.signed_head().unwrap() }.encode();
    assert!(k.take(&[Rec::Log { from: held as u64, records: log[held..].to_vec() }.encode(), head], now()).1.is_empty());
    assert!(k.for_device(&bob, now()).is_empty(), "a removed member's device is sent nothing");
    assert!(k.accounts_of(&bob).is_empty());
    assert!(!k.for_device(&public(w.alice.device()), now()).is_empty());
}

#[test]
fn an_old_placement_said_again_after_its_tombstone_ran_out_is_stale() {
    let w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("network-records.json");
    let c = key(CONTROLLER);
    let t0 = now();
    let old = place_seq(&c, &w.alice.id(), "db2", BOX1, t0 + 86_400, 5, false);
    {
        let k = Keeper::new(w.signers.clone(), Some(path.clone()));
        k.take(&w.all(), t0);
        assert!(k.take(std::slice::from_ref(&old), t0).1.is_empty());
        // a tombstone with a short life, taken, then run out
        assert!(k.take(&[place_seq(&c, &w.alice.id(), "db2", BOX1, t0 + 10, 6, true)], t0).1.is_empty());
    }
    // later, after a restart: the tombstone is gone from what is held
    let later = t0 + 20;
    let k = Keeper::open(w.signers.clone(), Some(path), later);
    assert_eq!(k.counts().4, 2, "the tombstone ran out; db and ci are held");
    assert_eq!(k.take(&[old], later).1, vec![Refused::Stale]);
    assert!(!k.networks(later).iter().any(|n| n.nodes.iter().any(|x| x.name == "db2")));
}

// The chain held already, given again, is nothing new: kept, a box would pass
// it on to the others and they back, without end (2026-12-12)
#[test]
fn the_chain_held_again_is_not_kept() {
    let w = World::new();
    let k = w.keeper();
    k.take(&w.all(), now());
    let again = kept::chain_record(&w.alice.chain);
    let (kept, refused) = k.take(&[again], now());
    assert!(kept.is_empty());
    assert_eq!(refused, vec![Refused::Stale]);
}

// The users log counts only up to a head the users Worker signed (accounts.md,
// Names: copies): a node takes no record past the newest signed head, so a
// device or box that restamps times (to skip a removal's wait, say) or
// leaves a record out is never taken; and two signed heads that do not chain
// are kept as proof the Worker forked, after which no log is taken.
#[test]
fn the_log_counts_only_up_to_a_head_the_worker_signed() {
    let w = World::new();
    let records = w.u.records();
    let head = w.u.signed_head().unwrap();
    assert_eq!(head.count, records.len() as u64);
    // pages with no head: checked, waiting, nothing counted
    let k = w.keeper();
    k.take(&kept::log_pages(&records), now());
    assert_eq!(k.counts().0, 0);
    assert!(k.signed_head().is_none());
    // the head: counted
    assert!(k.take(&[Rec::Head { head: head.clone() }.encode()], now()).1.is_empty());
    assert_eq!(k.counts().0, records.len());
    assert_eq!(k.signed_head(), Some(head.clone()));
    // a head not signed by the names key is forged
    let mut bad = head.clone();
    bad.count += 1;
    assert_eq!(k.take(&[Rec::Head { head: bad }.encode()], now()).1, vec![Refused::Forged]);

    // another history the record's own signers could sign, with no record
    // the Worker ordered: the last record restamped. Every signature and
    // rule checks, the hash chain is made again; but it never reaches the
    // signed head, so it waits and is never counted
    let fresh = w.keeper();
    let cut = records.len() - 1;
    let mut restamped = records.clone();
    let mut h = [0u8; 32];
    hex::decode_to_slice(&restamped[cut - 1].hash, &mut h).unwrap();
    restamped[cut].at += 7 * 86_400;
    let owner = w.signers.owner;
    let r = &restamped[cut];
    let kind = commonty_accounts_worker::wire::Kind::from_path(&r.signed.action).unwrap();
    let p = commonty_accounts_worker::wire::to_entry(&owner, kind, &r.signed, r.at).unwrap();
    let again = commonty_accounts_worker::wire::chain(&h, cut as u64, r.at, &commonty_accounts_worker::wire::signed_bytes(&owner, &p.act, &p.by), &p.sig.bytes());
    restamped[cut].hash = hex::encode(again);
    fresh.take(&kept::log_pages(&restamped), now());
    fresh.take(&[Rec::Head { head: head.clone() }.encode()], now());
    assert_eq!(fresh.counts().0, 0, "a log that does not reach the signed head is not counted");
    // the Worker's own pages then: counted
    fresh.take(&kept::log_pages(&records), now());
    assert_eq!(fresh.counts().0, records.len());

    // two signed heads at one count: the Worker's second history, kept as
    // proof; nothing more is taken
    let names = key(NAMES);
    let other = commonty_accounts_worker::wire::SignedHead::sign(&owner, &names, head.count, &[9; 32], head.at);
    assert_eq!(k.take(&[Rec::Head { head: other }.encode()], now()).1, vec![Refused::Forged]);
    assert!(k.forked().unwrap().contains("two heads"));
    assert_eq!(k.take(&w.log(), now()).1.iter().filter(|r| **r == Refused::Forged).count(), w.log().len());
}

// A device's place at a game server, as the box decides who may ask what of
// it (commonty-storage-net game.rs), from the same signed records
#[test]
fn a_devices_place_at_a_server_comes_from_the_signed_records() {
    use commonty_accounts_guests::access::Place;
    use commonty_network::records::game_place as place_there;
    let w = World::new();
    let k = w.keeper();
    k.take(&w.all(), now());
    let craft = commonty_accounts_guests::game_thing(&w.alice.id(), "craft");
    assert!(k.take(&[game_place(&w, &w.alice.id(), "craft", BOX2)], now()).1.is_empty());
    let on = nk(&key(BOX2));
    let at = |k: &Keeper, node: &str, d: &SigningKey| place_there(&k.facts(now()), &on, node, &nk(d));
    assert_eq!(at(&k, "craft.alice", w.alice.device()), Place::Owner);
    assert_eq!(at(&k, "craft.alice", w.bob.device()), Place::Nobody);
    assert_eq!(place_there(&k.facts(now()), &nk(&key(BOX1)), "craft.alice", &nk(w.alice.device())), Place::Nobody, "not on that box");
    let list = |v: u64, managers: Vec<Key>, invited: Vec<Key>| kept::Invites {
        thing: craft.clone(),
        version: v,
        managers: managers.iter().map(hex::encode).collect(),
        invited: invited.iter().map(hex::encode).collect(),
    };
    assert!(k.take(&[kept::sign_invites(w.alice.device(), &list(1, vec![], vec![w.bob.id()])).encode()], now()).1.is_empty());
    assert_eq!(at(&k, "craft.alice", w.bob.device()), Place::Player);
    assert!(k.take(&[kept::sign_invites(w.alice.device(), &list(2, vec![w.bob.id()], vec![])).encode()], now()).1.is_empty());
    assert_eq!(at(&k, "craft.alice", w.bob.device()), Place::Manager);
    // acme's server: alice has Manage over acme, bob is a member there
    assert!(k.take(&[game_place(&w, &w.acme, "arena", BOX2)], now()).1.is_empty());
    assert_eq!(at(&k, "arena.acme", w.alice.device()), Place::Manager);
    assert_eq!(at(&k, "arena.acme", w.bob.device()), Place::Player);
}

// A record that came before the log it needs (an account chain before the
// signed head that counts its account) is held and taken once the log
// arrives: refused as early and dropped, it was never sent again (the box
// that passed it on remembers it did), and a box missing alice's chain closed
// her laptop's connections for good (network-vm, 2026-12-22)
#[test]
fn a_chain_that_came_before_its_log_is_taken_when_the_log_comes() {
    let w = World::new();
    let records = w.u.records();
    let head = w.u.signed_head().unwrap();
    let k = w.keeper();
    // the pages, waiting for their head; the chains, early
    k.take(&kept::log_pages(&records), now());
    let (kept, refused) = k.take(&[kept::chain_record(&w.alice.chain), kept::chain_record(&w.bob.chain)], now());
    assert!(kept.is_empty());
    assert_eq!(refused, vec![Refused::Early, Refused::Early]);
    assert!(!on_any(&k, &nk(w.alice.device())));
    // the head: the log counts, and the chains held are taken with it
    let (kept, refused) = k.take(&[Rec::Head { head }.encode()], now());
    assert!(refused.is_empty(), "{refused:?}");
    assert_eq!(kept.len(), 3, "the head and both chains, to pass on");
    let nets = k.networks(now());
    let alice = nets.iter().find(|n| n.kind == Kind::Member && n.label == "alice").unwrap();
    assert!(alice.carries(&nk(&w.alice.devices[0].1)) && alice.carries(&nk(&w.alice.devices[1].1)));
}

// What waits cannot be turned against what it is for: only a chain valid by
// its own keys (or a list its signer speaks for) is held, each sender has its
// own share and pushes out only its own, an account's chain is held in a few
// copies at most, and with all held full nothing more is held, so one
// sender's flood of chains for accounts nobody has never pushes out alice's
// real chain sent by another
#[test]
fn a_flood_of_early_records_from_one_sender_never_pushes_out_anothers() {
    let w = World::new();
    let records = w.u.records();
    let head = w.u.signed_head().unwrap();
    let k = w.keeper();
    k.take(&kept::log_pages(&records), now());
    let (flooder, honest) = ([7u8; 32], [8u8; 32]);
    // the honest box's chain for alice, early
    assert_eq!(k.take_from(&[kept::chain_record(&w.alice.chain)], now(), honest).1, vec![Refused::Early]);
    // a flood of valid chains for accounts no log holds, more than a share
    let flood: Vec<Vec<u8>> = (100..(100 + kept::MOST_EARLY_PER_SENDER as u8 + 20))
        .map(|n| kept::chain_record(&Person::new(n, &[("laptop", n)]).chain))
        .collect();
    let (_, refused, _) = k.take_from(&flood, now(), flooder);
    assert!(refused.iter().all(|r| *r == Refused::Early), "{refused:?}");
    assert_eq!(k.early_held_from(&flooder), kept::MOST_EARLY_PER_SENDER, "a sender keeps only its share");
    assert_eq!(k.early_held_from(&honest), 1, "and pushes out none of another's");
    // a chain forged on the way is no chain: never held
    let mut b = base64::engine::general_purpose::STANDARD.decode(match Rec::decode(&kept::chain_record(&w.bob.chain)).unwrap() {
        Rec::Chain { chain } => chain,
        _ => unreachable!(),
    }).unwrap();
    let last = b.len() - 1;
    b[last] ^= 1;
    let forged = Rec::Chain { chain: base64::engine::general_purpose::STANDARD.encode(&b) }.encode();
    let before = k.early_held();
    k.take_from(&[forged], now(), flooder);
    assert_eq!(k.early_held(), before);
    // the head: alice's chain, held for the honest box, is taken
    let (kept, refused) = k.take(&[Rec::Head { head }.encode()], now());
    assert!(refused.is_empty(), "{refused:?}");
    assert!(kept.contains(&kept::chain_record(&w.alice.chain)));
    let nets = k.networks(now());
    let alice = nets.iter().find(|n| n.kind == Kind::Member && n.label == "alice").unwrap();
    assert!(alice.carries(&nk(w.alice.device())));
}

// All held is bounded, and full it holds nothing more rather than push out
// what others sent; one account's chain is held in a few copies at most
#[test]
fn early_records_held_are_bounded_in_all_and_per_account() {
    let w = World::new();
    let k = w.keeper();
    let per = kept::MOST_EARLY_PER_SENDER;
    let accounts = kept::MOST_EARLY / kept::MOST_EARLY_COPIES;
    let chains: Vec<Vec<u8>> = (0..accounts).map(|i| kept::chain_record(&Person::new(100 + i as u8, &[("laptop", 100 + i as u8)]).chain)).collect();
    // one account from five senders: held four times; the fifth asks again
    for s in 1..=4u8 {
        assert!(!k.take_from(&chains[..1], now(), [s; 32]).2);
    }
    assert!(k.take_from(&chains[..1], now(), [5; 32]).2, "a copy not held asks for everything again");
    assert_eq!(k.early_held(), kept::MOST_EARLY_COPIES);
    // senders at their share, each account in its copies, until all is full
    for s in 0..(kept::MOST_EARLY / per) {
        let from = (s * per) % accounts;
        k.take_from(&chains[from..from + per], now(), [10 + s as u8; 32]);
    }
    assert_eq!(k.early_held(), kept::MOST_EARLY);
    // one more sender, for an account nobody sent: nothing held, none pushed out
    let other = kept::chain_record(&Person::new(250, &[("laptop", 250)]).chain);
    assert!(k.take_from(&[other], now(), [200; 32]).2);
    assert_eq!(k.early_held(), kept::MOST_EARLY);
    assert_eq!(k.early_held_from(&[200; 32]), 0);
    let _ = w;
}

// A log page past what is held cannot be checked yet, so it is not held:
// its sender is asked for everything again instead
#[test]
fn a_log_page_past_the_log_held_asks_for_everything_again() {
    let w = World::new();
    let k = w.keeper();
    let pages = kept::log_pages(&w.u.records());
    let late = Rec::Log { from: 10_000, records: match Rec::decode(&pages[0]).unwrap() {
        Rec::Log { records, .. } => records,
        _ => unreachable!(),
    } }.encode();
    let (_, refused, again) = k.take_from(&[late], now(), [3; 32]);
    assert_eq!(refused, vec![Refused::Early]);
    assert_eq!(k.early_held(), 0);
    assert!(again, "asked for everything again, for this batch alone");
    // a batch beside it that held what it brought asks nothing
    assert!(!k.take_from(&[kept::chain_record(&w.alice.chain)], now(), [4; 32]).2);
}

// What is held runs out: a record that will never fit (its account never
// counted) frees its sender's share after EARLY_FOR
#[test]
fn an_early_record_runs_out() {
    let w = World::new();
    let k = w.keeper();
    let t = now();
    let stray = kept::chain_record(&Person::new(240, &[("laptop", 240)]).chain);
    k.take_from(&[stray], t, [9; 32]);
    assert_eq!(k.early_held(), 1);
    // anything taken later than EARLY_FOR lets it go
    k.take_from(&[b"{}".to_vec()], t + kept::EARLY_FOR, [1; 32]);
    assert_eq!(k.early_held(), 0);
}

// The hold costs nothing a follower can use: a batch that keeps nothing an
// early record waits for looks at none of them, so a full hold and a flood
// of junk batches cost what the junk costs; a head looks only at the
// chains it counts. Times are printed for the record.
#[test]
fn a_full_hold_costs_a_junk_batch_nothing() {
    let w = World::new();
    let records = w.u.records();
    let head = w.u.signed_head().unwrap();
    let k = w.keeper();
    k.take(&kept::log_pages(&records), now());
    let per = kept::MOST_EARLY_PER_SENDER;
    let accounts = kept::MOST_EARLY / kept::MOST_EARLY_COPIES;
    let chains: Vec<Vec<u8>> = (0..accounts).map(|i| kept::chain_record(&Person::new(100 + i as u8, &[("laptop", 100 + i as u8)]).chain)).collect();
    let t = std::time::Instant::now();
    for s in 0..(kept::MOST_EARLY / per) {
        let from = (s * per) % accounts;
        k.take_from(&chains[from..from + per], now(), [10 + s as u8; 32]);
    }
    let fill = t.elapsed();
    assert_eq!(k.early_held(), kept::MOST_EARLY);
    // a thousand junk batches beside the full hold
    let junk: Vec<Vec<u8>> = (0..16).map(|i| format!("{{\"kind\":\"junk\",\"n\":{i}}}").into_bytes()).collect();
    let t = std::time::Instant::now();
    for _ in 0..1000 {
        k.take_from(&junk, now(), [3; 32]);
    }
    let flood = t.elapsed();
    // the head: only alice's and bob's chains are looked at, none of the held
    let t = std::time::Instant::now();
    k.take(&[Rec::Head { head }.encode()], now());
    let head_take = t.elapsed();
    // what each batch cost before (58c726c6): every held record decoded and
    // its chain checked again, under the write lock
    let t = std::time::Instant::now();
    for c in &chains {
        let Some(Rec::Chain { chain }) = Rec::decode(c) else { unreachable!() };
        let a = Account::decode(&base64::engine::general_purpose::STANDARD.decode(chain).unwrap()).unwrap();
        assert!(a.valid());
    }
    let one_retry = t.elapsed() * (kept::MOST_EARLY / accounts) as u32;
    let bytes: usize = chains.iter().map(|c| c.len()).sum::<usize>() * kept::MOST_EARLY_COPIES;
    eprintln!("hold filled ({} records, {bytes} bytes) in {fill:?}; 1000 junk batches in {flood:?} (before: {one_retry:?} per batch, {:?} for 1000); a head beside the full hold in {head_take:?}", kept::MOST_EARLY, one_retry * 1000);
    assert!(flood < std::time::Duration::from_secs(2), "{flood:?}");
    assert_eq!(k.early_held(), kept::MOST_EARLY, "none of the held is counted by the log");
}

// The network key (docs/design/network-locked.md, The key): alice's tablet
// signs one, by itself and by the key named

const NET: u8 = 121;
const DAY: u64 = 86_400;

fn net_key(account: Key, device: &SigningKey, own: Option<&SigningKey>, number: u64) -> Vec<u8> {
    netkey::sign(account, public(device), |m| device.sign(m).to_bytes(), own, number).encode()
}

fn carrier_of(k: &Keeper, at: u64, label: &str, kind: Kind, name: &str) -> Vec<NodeKey> {
    k.networks(at).iter().filter(|n| n.label == label && n.kind == kind).flat_map(|n| n.nodes.iter().filter(|x| x.name == name).map(|x| x.carrier)).collect()
}

#[test]
fn a_network_key_carries_its_device_on_its_owners_networks_and_never_on_an_organisations() {
    let w = World::new();
    let k = w.keeper();
    k.take(&w.all(), now());
    let arena = place_seq_game(&w.acme, "arena");
    k.take(&[game_place(&w, &w.alice.id(), "craft", BOX1), arena], now());
    let (t, tablet, net) = (now(), key(25), nk(&key(NET)));
    let addresses = |k: &Keeper| k.networks(t).iter().flat_map(|n| n.nodes.iter().map(|x| (n.id, x.key(), x.v6))).collect::<Vec<_>>();
    let before = addresses(&k);
    // a record without a key says the device knows it, and changes nothing
    assert!(k.take(&[net_key(w.alice.id(), &tablet, None, t)], t).1.is_empty());
    assert_eq!(carrier_of(&k, t, "alice", Kind::Member, "tablet"), [nk(&tablet)]);
    assert!(k.take(&[net_key(w.alice.id(), &tablet, Some(&key(NET)), t + 1)], t).1.is_empty());
    assert_eq!(carrier_of(&k, t, "alice", Kind::Member, "tablet"), [net]);
    assert_eq!(carrier_of(&k, t, "alice", Kind::Game, "tablet"), [net], "her own game server");
    assert_eq!(carrier_of(&k, t, "acme", Kind::Org, "tablet"), [nk(&tablet)]);
    assert_eq!(carrier_of(&k, t, "acme", Kind::Game, "tablet"), [nk(&tablet)], "the organisation's game server");
    assert_eq!(carrier_of(&k, t, "alice", Kind::Member, "laptop"), [nk(&key(21))], "her other device goes on");
    assert_eq!(addresses(&k), before, "addresses come from names");
    // and back
    assert!(k.take(&[net_key(w.alice.id(), &tablet, None, t + 2)], t).1.is_empty());
    assert!(!on_any(&k, &net));
}

#[test]
fn a_network_key_is_its_devices_and_its_own_word_and_nobody_elses_key() {
    let w = World::new();
    let k = w.keeper();
    k.take(&w.all(), now());
    let (t, tablet, laptop, own) = (now(), key(25), key(21), key(NET));
    let good = net_key(w.alice.id(), &tablet, Some(&own), t);
    let edit = |f: &dyn Fn(&mut String, &mut String, &mut Option<String>)| {
        let Some(Rec::NetKey { mut body, mut sig, mut own }) = Rec::decode(&good) else { panic!() };
        f(&mut body, &mut sig, &mut own);
        Rec::NetKey { body, sig, own }.encode()
    };
    let hexed = |s: &SigningKey| hex::encode(public(s));
    assert!(k.take(&[net_key(w.alice.id(), &laptop, Some(&key(122)), t)], t).1.is_empty());
    let before = (k.all(), k.networks(t));
    for (what, r) in [
        ("another device's word", edit(&|b, _, _| *b = b.replace(&hexed(&tablet), &hexed(&laptop)))),
        ("a stranger's device", net_key(w.alice.id(), &key(99), Some(&own), t)),
        ("another account's", net_key(w.bob.id(), &tablet, Some(&own), t)),
        ("changed after signing", edit(&|b, _, _| *b = b.replace(&t.to_string(), &(t + 5).to_string()))),
        ("without the key's own word", edit(&|_, _, o| *o = None)),
        ("the key's word on another record", {
            let Some(Rec::NetKey { own: other, .. }) = Rec::decode(&net_key(w.alice.id(), &tablet, Some(&own), t + 9)) else { panic!() };
            edit(&|_, _, o| *o = other.clone())
        }),
        ("the device's signature in the key's place", edit(&|_, s, o| *o = Some(s.clone()))),
        ("a signature not canonical", edit(&|_, s, _| *s = non_canonical(s))),
        ("its own device's key", net_key(w.alice.id(), &tablet, Some(&tablet), t)),
        ("another account's device's key", net_key(w.alice.id(), &tablet, Some(w.bob.device()), t)),
        ("a box's key", net_key(w.alice.id(), &tablet, Some(&key(BOX1)), t)),
        ("another device's network key", net_key(w.alice.id(), &tablet, Some(&key(122)), t)),
        ("not a record", edit(&|b, _, _| b.push(' '))),
    ] {
        let (kept, refused) = k.take(&[r], t);
        assert!(kept.is_empty() && refused.len() == 1, "{what}: {refused:?}");
        assert!((k.all(), k.networks(t)) == before, "{what} changed what is held");
    }
    assert!(k.take(&[good], t).1.is_empty(), "nothing refused stands in the way of the true one");
}

#[test]
fn a_network_key_ends_by_itself_and_none_lasts_longer() {
    let w = World::new();
    let k = w.keeper();
    let (t, tablet, own) = (now(), key(25), key(NET));
    k.take(&w.all(), t);
    // ahead of the clock by more than a day: not now, and no room taken
    assert_eq!(k.take(&[net_key(w.alice.id(), &tablet, Some(&own), t + DAY + 1)], t).1, [Refused::Ahead]);
    let long = netkey::sign_until(w.alice.id(), public(&tablet), |m| tablet.sign(m).to_bytes(), Some(&own), t, t + 30 * DAY + 1);
    assert_eq!(k.take(&[long.encode()], t).1, [Refused::Forged]);
    // the device's clock set right: the next is taken at once
    assert!(k.take(&[net_key(w.alice.id(), &tablet, Some(&own), t)], t).1.is_empty());
    let on = |at| carrier_of(&k, at, "alice", Kind::Member, "tablet");
    assert_eq!(on(t + 30 * DAY - 1), [nk(&own)]);
    assert_eq!(on(t + 30 * DAY), [nk(&tablet)], "ended without a word from anybody");
    // and goes from what is kept with whatever comes next
    let rec = |k: &Keeper| k.all().iter().any(|r| matches!(Rec::decode(r), Some(Rec::NetKey { .. })));
    assert!(rec(&k));
    k.take(&[net_key(w.alice.id(), &tablet, Some(&own), t)], t + 31 * DAY);
    assert!(!rec(&k));
}

#[test]
fn an_old_network_key_never_comes_back() {
    let mut w = World::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("records.json");
    let open = |at| Keeper::open(w.signers.clone(), Some(file.clone()), at);
    let (t, tablet, own) = (now(), key(25), key(NET));
    let (old, off) = (net_key(w.alice.id(), &tablet, Some(&own), t), net_key(w.alice.id(), &tablet, None, t + 10));
    let k = open(t);
    k.take(&w.all(), t);
    assert!(k.take(std::slice::from_ref(&old), t).1.is_empty());
    assert!(open(t).networks(t).iter().any(|n| n.carries(&nk(&own))), "kept over a restart");
    assert!(k.take(&[off], t).1.is_empty());
    for (what, k) in [("at once", k), ("after a restart", open(t))] {
        assert_eq!(k.take(std::slice::from_ref(&old), t).1, [Refused::Stale], "{what}");
    }
    // the records gone from the disk, or a release that knew no such record
    // wrote them: the mark is apart
    fn lose(dir: &std::path::Path) {
        for f in std::fs::read_dir(dir).unwrap() {
            let f = f.unwrap().path();
            if f.is_dir() {
                lose(&f);
            } else if !f.to_string_lossy().contains("netkeys") {
                std::fs::remove_file(f).unwrap();
            }
        }
    }
    lose(dir.path());
    assert!(!file.exists());
    let k = open(t);
    k.take(&w.all(), t);
    assert_eq!(k.take(std::slice::from_ref(&old), t).1, [Refused::Stale], "the records lost");
    // the device removed: its key goes in the same step, and its record with it
    let k = w.keeper();
    k.take(&w.all(), t);
    k.take(std::slice::from_ref(&old), t);
    assert!(on_any(&k, &nk(&own)));
    w.alice.keep_only(&["laptop"]);
    assert!(k.take(&[kept::chain_record(&w.alice.chain)], t).1.is_empty());
    assert!(!on_any(&k, &nk(&own)) && !on_any(&k, &nk(&tablet)));
    assert!(!k.all().contains(&old));
    k.take(&[old, net_key(w.alice.id(), &tablet, Some(&own), t + 20)], t);
    assert!(!on_any(&k, &nk(&own)));
}

// What a box sends: a device goes on hearing of its own networks when its
// network key carries it, and the key itself (net_records.rs) hears of those
// alone, never of an organisation's things
#[test]
fn a_network_key_is_sent_its_own_networks_and_no_more() {
    let mut w = World::new();
    let k = w.keeper();
    let (t, tablet, net) = (now(), key(25), public(&key(NET)));
    k.take(&w.all(), t);
    k.take(&[game_place(&w, &w.alice.id(), "craft", BOX1), place_seq_game(&w.acme, "arena")], t);
    let sent = |k: &Keeper, who: &Key| k.for_device(who, t).into_iter().collect::<std::collections::BTreeSet<_>>();
    let before = sent(&k, &public(&tablet));
    assert!(k.for_networks(&net, t).is_empty(), "nothing before it is anybody's");
    let rec = net_key(w.alice.id(), &tablet, Some(&key(NET)), t);
    assert!(k.take(std::slice::from_ref(&rec), t).1.is_empty());
    let after = sent(&k, &public(&tablet));
    assert!(before.is_subset(&after) && after.contains(&rec));
    let by_key: std::collections::BTreeSet<_> = k.for_networks(&net, t).into_iter().collect();
    assert_eq!(by_key, k.for_networks(&public(&tablet), t).into_iter().collect(), "the same to the device itself");
    assert!(by_key.is_subset(&after) && by_key.contains(&rec));
    let said: String = by_key.iter().map(|r| String::from_utf8_lossy(r).into_owned()).collect();
    assert!(!by_key.iter().any(|r| matches!(Rec::decode(r), Some(Rec::Access { .. }))) && !said.contains("arena") && !said.contains("\\\"ci\\\""), "acme's");
    assert!(sent(&k, &net).is_empty(), "the feed's records are for devices");
    // enough to make those networks, the same as here
    let mine = |k: &Keeper| k.networks(t).into_iter().filter(|n| n.label == "alice").collect::<Vec<_>>();
    let d = w.keeper();
    assert!(d.take(&k.for_networks(&net, t), t).1.is_empty());
    assert_eq!(mine(&d), mine(&k));
    assert!(!d.networks(t).iter().any(|n| n.label == "acme" && !n.nodes.is_empty()), "no network of acme's");
    // another member's device hears nothing of it
    assert!(!sent(&k, &public(w.bob.device())).contains(&rec));
    // removed: nothing any more
    w.alice.keep_only(&["laptop"]);
    k.take(&[kept::chain_record(&w.alice.chain)], t);
    assert!(k.for_networks(&net, t).is_empty() && k.for_networks(&public(&tablet), t).is_empty());
}

// The record may come before the chain that lists its device
#[test]
fn a_network_key_that_came_before_its_device_waits_for_it() {
    let w = World::new();
    let whole = kept::chain_record(&w.alice.chain);
    let t = now();
    let k = w.keeper();
    k.take(&w.log(), t);
    let rec = net_key(w.alice.id(), &key(25), Some(&key(NET)), t);
    let (kept, refused, again) = k.take_from(std::slice::from_ref(&rec), t, [9; 32]);
    assert!(kept.is_empty() && refused == [Refused::Early] && !again);
    let (kept, ..) = k.take_from(&[whole], t, [8; 32]);
    assert!(kept.contains(&rec), "and goes on to the other boxes");
    assert!(on_any(&k, &nk(&key(NET))));
}

fn place_seq_game(owner: &Key, name: &str) -> Vec<u8> {
    let p = Placement {
        owner: hex::encode(owner),
        name: name.into(),
        kind: "game-server".into(),
        carrier: hex::encode(public(&key(BOX2))),
        thing: commonty_accounts_guests::game_thing(owner, name),
        until: now() + 3600,
        seq: 1,
        gone: false,
    };
    Rec::Placement(book::sign(&key(CONTROLLER), &p)).encode()
}

// Over a connection: the locked device hears what makes its networks, then
// each newer record, then that it was removed
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_box_tells_a_network_key_of_its_networks_and_of_its_removal() {
    use commonty_network::net_records::{follow, Records, ALPN, PER_KEY};
    let mut w = tokio::task::spawn_blocking(World::new).await.unwrap();
    let (switch, roster) = (Switch::new(), Roster::new());
    let (t, net) = (now(), key(NET));
    let k = Arc::new(w.keeper());
    k.take(&w.all(), t);
    k.take(&[net_key(w.alice.id(), &key(25), Some(&net), t)], t);
    roster.set(nk(&key(BOX1)), Peer { kind: PeerKind::Box, name: "box".into(), owner: String::new() });
    for d in [&net, &key(99)] {
        roster.set(nk(d), Peer { kind: PeerKind::Device, name: "x".into(), owner: commonty_network::NET_ONLY.into() });
    }
    let at_box: Arc<dyn Transport> = switch.node(nk(&key(BOX1)), roster.clone(), vec![ALPN.to_vec()]);
    let records = Records::new(k.clone());
    tokio::spawn(async move {
        while let Some(c) = at_box.accept().await {
            tokio::spawn(records.clone().answer(c));
        }
    });
    let to = NodeAddr::new(nk(&key(BOX1)));
    let locked = switch.node(nk(&net), roster.clone(), vec![]);
    let mine = Arc::new(w.keeper());
    let heard = Arc::new(std::sync::Mutex::new((0usize, Vec::<Vec<u8>>::new())));
    let (m, h) = (mine.clone(), heard.clone());
    let conn = locked.dial(&to, ALPN).await.unwrap();
    let ended = tokio::spawn(async move {
        follow(&conn, |recs, whole| {
            m.take(&recs, now());
            let mut h = h.lock().unwrap();
            h.0 += usize::from(whole);
            h.1.extend(recs);
        })
        .await
    });
    until("all there is", || heard.lock().unwrap().0 > 0).await;
    let nets = |k: &Keeper| k.networks(t).into_iter().filter(|n| n.label == "alice").collect::<Vec<_>>();
    assert_eq!(nets(&mine), nets(&k));
    // a new computer of hers, and nothing sent twice; the organisation's: no word
    let before = heard.lock().unwrap().1.len();
    k.take(&[w.placement(&w.acme, "ci9", BOX2, t + 3000)], t);
    k.take(&[w.placement(&w.alice.id(), "db2", BOX1, t + 3000)], t);
    until("the new computer", || nets(&mine) == nets(&k)).await;
    let new = heard.lock().unwrap().1[before..].to_vec();
    assert!(new.len() == 1 && String::from_utf8_lossy(&new[0]).contains("db2"), "{}", new.len());
    // a key on nobody's networks hears nothing at all
    let stranger = switch.node(nk(&key(99)), roster.clone(), vec![]).dial(&to, ALPN).await.unwrap();
    let mut said = 0;
    let _ = tokio::time::timeout(Duration::from_secs(5), follow(&stranger, |r, _| said += r.len() + 1)).await.expect("closed at once");
    assert_eq!(said, 0);
    // more connections of one key than it may have
    let mut open = vec![];
    for _ in 1..PER_KEY {
        open.push(locked.dial(&to, ALPN).await.unwrap());
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let over = locked.dial(&to, ALPN).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), over.closed()).await.expect("one too many");
    // removed: the chain that says so comes, and the box ends it
    w.alice.keep_only(&["laptop"]);
    let chain = kept::chain_record(&w.alice.chain);
    assert!(k.take(std::slice::from_ref(&chain), now()).1.is_empty());
    assert!(tokio::time::timeout(Duration::from_secs(10), ended).await.expect("the box ends it").unwrap().is_ok());
    assert_eq!(heard.lock().unwrap().1.last(), Some(&chain));
    assert!(!on_any(&mine, &nk(&net)) && !on_any(&mine, &nk(&key(25))));
}

// What a relay asks of a network key's record
#[test]
fn a_network_keys_record_stands_until_a_newer_one_is_known() {
    let w = World::new();
    let k = w.keeper();
    let t = now();
    let of = |own: u8, n: u64| {
        let Some(Rec::NetKey { body, sig, own }) = Rec::decode(&net_key(w.alice.id(), &key(25), Some(&key(own)), n)) else { panic!() };
        netkey::check(&body, &sig, own.as_deref(), t).unwrap()
    };
    let space = w.alice.keys.owner();
    assert!(!k.net_key_stands(&space, &of(NET, t)), "nobody it knows");
    k.take(&w.all(), t);
    assert!(k.net_key_stands(&space, &of(NET, t)), "one it did not hear of yet");
    assert!(!k.net_key_stands(&w.bob.keys.owner(), &of(NET, t)), "another's space");
    k.take(&[net_key(w.alice.id(), &key(25), Some(&key(NET)), t)], t);
    assert!(k.net_key_stands(&space, &of(NET, t)) && k.net_key_stands(&space, &of(122, t + 1)));
    assert!(!k.net_key_stands(&space, &of(122, t)), "another key by the same number");
    k.take(&[net_key(w.alice.id(), &key(25), None, t + 1)], t);
    assert!(!k.net_key_stands(&space, &of(NET, t)), "turned off");
}
